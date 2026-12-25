use bosc_ir::{
    BytecodeArtifactIR, BytecodeLineMapEntryIR, CodeunitIR, FieldValidationIR, MethodIR, ModelIR,
    StateMachineIR, TableLogicExtensionIR, TableLogicIR, TriggerIR,
};
use rquickjs::{context::intrinsic, Context, Module, Runtime};
use sha2::{Digest, Sha256};

thread_local! {
    static QJS_COMPILER: Result<Runtime, String> = (|| {
        let rt = Runtime::new().map_err(|e| format!("Failed to initialize QuickJS runtime: {}", e))?;
        rt.set_memory_limit(32 * 1024 * 1024);
        Ok(rt)
    })();
}

/// Ahead-of-Time QuickJS Bytecode Compiler
pub struct BytecodeCompiler;

impl BytecodeCompiler {
    /// Compiles an arbitrary JavaScript/ESM string into raw QuickJS bytecode bytes
    pub fn compile_js_to_bytecode(name: &str, js_source: &str) -> Result<Vec<u8>, String> {
        QJS_COMPILER.with(|cell| {
            let rt = cell.as_ref().map_err(|e| e.clone())?;
            let bytecode = {
                let ctx = Context::custom::<(intrinsic::Eval, intrinsic::RegExpCompiler)>(rt)
                    .map_err(|e| format!("Failed to initialize QuickJS context: {}", e))?;
                ctx.with(|ctx| {
                    let module = Module::declare(ctx.clone(), name, js_source)
                        .map_err(|e| format!("Module declaration failed for '{}': {}", name, e))?;

                    module
                        .write(Default::default())
                        .map_err(|e| format!("Bytecode serialization failed for '{}': {}", name, e))
                })
            };
            rt.run_gc();
            bytecode
        })
    }

    fn emit_codeunit_method_body(
        js: &mut String,
        indent: &str,
        owner_name: &str,
        m: &MethodIR,
        line_map: &mut Vec<BytecodeLineMapEntryIR>,
    ) {
        let param_list = m
            .params
            .iter()
            .map(|(p, _)| p.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let body = m.script.as_deref().unwrap_or("return null;");
        js.push_str(&format!("{indent}static {}({}) {{\n", m.name, param_list));
        if !m.params.is_empty() {
            let first_param = &m.params[0].0;
            let unpack_checks = m
                .params
                .iter()
                .map(|(p, _)| format!("'{p}' in __src"))
                .collect::<Vec<_>>()
                .join(" || ");
            js.push_str(&format!(
                "{indent}  if (typeof {first_param} === 'object' && {first_param} !== null) {{\n"
            ));
            js.push_str(&format!(
                "{indent}    var __src = ({first_param}.rec && typeof {first_param}.rec === 'object') ? {first_param}.rec : {first_param};\n"
            ));
            js.push_str(&format!("{indent}    if ({unpack_checks}) {{\n"));
            for (p, _) in &m.params {
                if p != first_param {
                    if p == "ctx" || p == "xRec" {
                        js.push_str(&format!(
                            "{indent}      var {p} = __src.{p} !== undefined ? __src.{p} : {p};\n"
                        ));
                    } else {
                        js.push_str(&format!("{indent}      var {p} = __src.{p};\n"));
                    }
                }
            }
            js.push_str(&format!(
                "{indent}      if ('{first_param}' in __src) {{ {first_param} = __src.{first_param}; }}\n"
            ));
            js.push_str(&format!("{indent}    }}\n"));
            if first_param != "rec" && !m.params.iter().any(|(p, _)| p == "rec") {
                js.push_str(&format!("{indent}    var rec = __src;\n"));
            }
            js.push_str(&format!("{indent}  }}\n"));
        }
        let gen_line_start = (js.bytes().filter(|&b| b == b'\n').count() as u32) + 1;
        let gen_line_count = (body.bytes().filter(|&b| b == b'\n').count() as u32) + 1;
        if m.body_line > 0 {
            line_map.push(BytecodeLineMapEntryIR {
                gen_line_start,
                gen_line_count,
                source_file: m.source_file.clone(),
                bos_line_start: m.body_line,
                owner: format!("{}.{}", owner_name, m.name),
            });
        }
        js.push_str(&format!("{indent}  {}\n", body));
        js.push_str(&format!("{indent}}}\n"));
    }

    /// Helper to compute SHA-256 hash of source code
    pub fn compute_source_hash(source: &str) -> String {
        let mut hasher = Sha256::new();
        hasher.update(source.as_bytes());
        format!("{:064x}", hasher.finalize())
    }

    fn finalize_artifact(
        name: impl Into<String>,
        object_type: &str,
        js: String,
        include_source: bool,
        line_map: Vec<BytecodeLineMapEntryIR>,
    ) -> Result<BytecodeArtifactIR, String> {
        let name = name.into();
        let source_hash = Self::compute_source_hash(&js);
        let bytecode = Self::compile_js_to_bytecode(&name, &js)?;
        let artifact = BytecodeArtifactIR::new(name, object_type, bytecode, source_hash)
            .with_line_map(line_map);
        Ok(if include_source {
            artifact.with_source_min(js)
        } else {
            artifact
        })
    }

    /// Compiles a CodeunitIR into a verified BytecodeArtifactIR (.qbc)
    pub fn compile_codeunit(cu: &CodeunitIR) -> Result<BytecodeArtifactIR, String> {
        Self::compile_codeunit_with_options(cu, false)
    }

    /// Compiles a CodeunitIR with optional minified JS source embedding.
    pub fn compile_codeunit_with_options(
        cu: &CodeunitIR,
        include_source: bool,
    ) -> Result<BytecodeArtifactIR, String> {
        let mut js = String::new();
        let mut line_map = Vec::new();
        js.push_str(&format!("// BOS AOT Compiled Codeunit: {}\n", cu.name));
        js.push_str(&format!("export class {} {{\n", cu.name));

        for m in &cu.methods {
            Self::emit_codeunit_method_body(&mut js, "  ", &cu.name, m, &mut line_map);
        }

        js.push_str("}\n");
        js.push_str(&format!("export default {};\n", cu.name));

        Self::finalize_artifact(cu.name.clone(), "codeunit", js, include_source, line_map)
    }

    /// Emit a `validate_<field>` static method using internal parameter slots
    /// (`__rec, __val, __oldVal, __ctx`) that can never collide with author-chosen names,
    /// then bind each author name to the correct value inside the body. This guarantees
    /// two things at once: the generated function never declares duplicate parameters
    /// (which would fail compilation of the whole module), and the author's first param
    /// always means the NEW value and the second the OLD value — even when a name is
    /// `rec`, `ctx`, or one of the canonical slot names. The runtime AOT runner invokes a
    /// 4-arity validate positionally as `(rec, val, oldVal, ctx)`.
    fn emit_validate_fn(indent: &str, field: &str, param: &str, old: &str, body: &str) -> String {
        let mut aliases = String::new();
        // Author's new-value and old-value names, bound explicitly (deduped if equal).
        aliases.push_str(&format!("var {param} = __val; "));
        if old != param {
            aliases.push_str(&format!("var {old} = __oldVal; "));
        }
        // Expose `rec` and `ctx` under their canonical names unless the author reused them.
        if param != "rec" && old != "rec" {
            aliases.push_str("var rec = __rec; ");
        }
        if param != "ctx" && old != "ctx" {
            aliases.push_str("var ctx = __ctx; ");
        }
        format!(
            "{indent}static validate_{field}(__rec, __val, __oldVal, __ctx) {{\n{indent}  {aliases}{body}\n{indent}}}\n"
        )
    }

    /// Compiles a TableLogicIR into a verified BytecodeArtifactIR (.qbc)
    fn emit_tablelogic_class_body(
        js: &mut String,
        indent: &str,
        owner_name: &str,
        triggers: &[TriggerIR],
        field_validations: &[FieldValidationIR],
        methods: &[MethodIR],
        line_map: &mut Vec<BytecodeLineMapEntryIR>,
    ) {
        for trig in triggers {
            let param_list = if trig.params.is_empty() {
                "rec, ctx".to_string()
            } else {
                trig.params.join(", ")
            };
            let body = trig.script.as_deref().unwrap_or("");
            js.push_str(&format!("{indent}static {}({}) {{\n", trig.name, param_list));
            let gen_line_start = (js.bytes().filter(|&b| b == b'\n').count() as u32) + 1;
            let gen_line_count = (body.bytes().filter(|&b| b == b'\n').count() as u32) + 1;
            if trig.body_line > 0 {
                line_map.push(BytecodeLineMapEntryIR {
                    gen_line_start,
                    gen_line_count,
                    source_file: trig.source_file.clone(),
                    bos_line_start: trig.body_line,
                    owner: format!("{}.{}", owner_name, trig.name),
                });
            }
            js.push_str(&format!("{indent}  {}\n", body));
            js.push_str(&format!("{indent}}}\n"));
        }

        for val in field_validations {
            let old_param = val.old_param_name.as_deref().unwrap_or("xRec");
            js.push_str(&Self::emit_validate_fn(
                indent,
                &val.field_name,
                &val.param_name,
                old_param,
                &val.script,
            ));
        }

        for m in methods {
            let param_list = m
                .params
                .iter()
                .map(|(p, _)| p.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            let body = m.script.as_deref().unwrap_or("return null;");
            js.push_str(&format!("{indent}static {}({}) {{\n", m.name, param_list));
            let gen_line_start = (js.bytes().filter(|&b| b == b'\n').count() as u32) + 1;
            let gen_line_count = (body.bytes().filter(|&b| b == b'\n').count() as u32) + 1;
            if m.body_line > 0 {
                line_map.push(BytecodeLineMapEntryIR {
                    gen_line_start,
                    gen_line_count,
                    source_file: m.source_file.clone(),
                    bos_line_start: m.body_line,
                    owner: format!("{}.{}", owner_name, m.name),
                });
            }
            js.push_str(&format!("{indent}  {}\n", body));
            js.push_str(&format!("{indent}}}\n"));
        }
    }

    fn compile_tablelogic_parts(
        name: &str,
        target_table: &str,
        triggers: &[TriggerIR],
        field_validations: &[FieldValidationIR],
        methods: &[MethodIR],
        object_type: &str,
        include_source: bool,
    ) -> Result<BytecodeArtifactIR, String> {
        let mut js = String::new();
        let mut line_map = Vec::new();
        js.push_str(&format!(
            "// BOS AOT Compiled {}: {} for {}\n",
            object_type, name, target_table
        ));
        js.push_str(&format!("export class __BosTableLogic_{} {{\n", name));
        Self::emit_tablelogic_class_body(
            &mut js,
            "  ",
            name,
            triggers,
            field_validations,
            methods,
            &mut line_map,
        );
        js.push_str("}\n");
        js.push_str(&format!("export default __BosTableLogic_{};\n", name));

        Self::finalize_artifact(name.to_string(), object_type, js, include_source, line_map)
    }

    /// Compiles a TableLogicIR into a verified BytecodeArtifactIR (.qbc)
    pub fn compile_tablelogic(tl: &TableLogicIR) -> Result<BytecodeArtifactIR, String> {
        Self::compile_tablelogic_with_options(tl, false)
    }

    /// Compiles a TableLogicIR with optional minified JS source embedding.
    pub fn compile_tablelogic_with_options(
        tl: &TableLogicIR,
        include_source: bool,
    ) -> Result<BytecodeArtifactIR, String> {
        Self::compile_tablelogic_parts(
            &tl.name,
            &tl.target_table,
            &tl.triggers,
            &tl.field_validations,
            &tl.methods,
            "tablelogic",
            include_source,
        )
    }

    /// Compiles a TableLogicExtensionIR into a verified BytecodeArtifactIR (.qbc)
    pub fn compile_tablelogic_extension(
        tle: &TableLogicExtensionIR,
    ) -> Result<BytecodeArtifactIR, String> {
        Self::compile_tablelogic_extension_with_options(tle, false)
    }

    /// Compiles a TableLogicExtensionIR with optional minified JS source embedding.
    pub fn compile_tablelogic_extension_with_options(
        tle: &TableLogicExtensionIR,
        include_source: bool,
    ) -> Result<BytecodeArtifactIR, String> {
        Self::compile_tablelogic_parts(
            &tle.name,
            &tle.target_table,
            &tle.triggers,
            &tle.field_validations,
            &tle.methods,
            "tablelogicextension",
            include_source,
        )
    }

    /// Compiles a StateMachineIR into a verified BytecodeArtifactIR (.qbc)
    pub fn compile_statemachine(sm: &StateMachineIR) -> Result<BytecodeArtifactIR, String> {
        Self::compile_statemachine_with_options(sm, false)
    }

    /// Compiles a StateMachineIR with optional minified JS source embedding.
    pub fn compile_statemachine_with_options(
        sm: &StateMachineIR,
        include_source: bool,
    ) -> Result<BytecodeArtifactIR, String> {
        let mut js = String::new();
        js.push_str(&format!("// BOS AOT Compiled StateMachine: {} for {}\n", sm.name, sm.target_table));
        js.push_str(&format!("export class {} {{\n", sm.name));
        js.push_str(&format!("  static initial = {:?};\n", sm.initial_state));

        js.push_str("  static transitions = [\n");
        for t in &sm.transitions {
            let from_json = serde_json::to_string(&t.from_states).unwrap_or_else(|_| "[]".to_string());
            js.push_str(&format!(
                "    {{ name: {:?}, from: {}, to: {:?} }},\n",
                t.name, from_json, t.to_state
            ));
        }
        js.push_str("  ];\n");

        js.push_str("}\n");
        js.push_str(&format!("export default {};\n", sm.name));

        Self::finalize_artifact(sm.name.clone(), "statemachine", js, include_source, Vec::new())
    }

    /// Compiles all logic meta-objects in a ModelIR into an aggregated pre-linked package bundle (.qbc)
    pub fn compile_package_bundle(package_name: &str, model: &ModelIR) -> Result<BytecodeArtifactIR, String> {
        Self::compile_package_bundle_with_options(package_name, model, false)
    }

    /// Compiles the aggregated pre-linked package bundle (.qbc) with optional source embedding.
    pub fn compile_package_bundle_with_options(
        package_name: &str,
        model: &ModelIR,
        include_source: bool,
    ) -> Result<BytecodeArtifactIR, String> {
        let mut js = String::new();
        let mut line_map = Vec::new();
        js.push_str(&format!("// BOS Monolithic Pre-Linked Bytecode Bundle: {}\n", package_name));
        js.push_str("export const bundle = {\n");

        // Codeunits
        js.push_str("  codeunits: {\n");
        for cu in &model.codeunits {
            js.push_str(&format!("    {}: class {{\n", cu.name));
            for m in &cu.methods {
                Self::emit_codeunit_method_body(&mut js, "      ", &cu.name, m, &mut line_map);
            }
            js.push_str("    },\n");
        }
        js.push_str("  },\n");

        // TableLogics & TableLogicExtensions
        js.push_str("  tablelogics: {\n");
        for tl in &model.table_logics {
            js.push_str(&format!("    {}: class {{\n", tl.name));
            Self::emit_tablelogic_class_body(
                &mut js,
                "      ",
                &tl.name,
                &tl.triggers,
                &tl.field_validations,
                &tl.methods,
                &mut line_map,
            );
            js.push_str("    },\n");
        }
        js.push_str("  },\n");

        js.push_str("  tablelogicextensions: {\n");
        for tle in &model.table_logic_extensions {
            js.push_str(&format!("    {}: class {{\n", tle.name));
            Self::emit_tablelogic_class_body(
                &mut js,
                "      ",
                &tle.name,
                &tle.triggers,
                &tle.field_validations,
                &tle.methods,
                &mut line_map,
            );
            js.push_str("    },\n");
        }
        js.push_str("  },\n");

        js.push_str("};\n");
        js.push_str("export default bundle;\n");

        let bundle_name = format!("{}.bundle", package_name);
        Self::finalize_artifact(bundle_name, "bundle", js, include_source, line_map)
    }

    /// Compile every logic artifact plus the aggregated bundle for a `ModelIR`.
    /// When there are >= 4 artifacts and multiple hardware threads, fans out across
    /// `std::thread::scope` (reusing each worker thread's `QJS_COMPILER`) and returns
    /// artifacts in deterministic order.
    pub fn compile_model_artifacts(
        package_name: &str,
        model: &ModelIR,
        include_source: bool,
    ) -> Result<Vec<BytecodeArtifactIR>, String> {
        enum CompileTask<'a> {
            Codeunit(&'a CodeunitIR),
            TableLogic(&'a TableLogicIR),
            TableLogicExtension(&'a TableLogicExtensionIR),
            StateMachine(&'a StateMachineIR),
            Bundle,
        }

        let total = model.codeunits.len()
            + model.table_logics.len()
            + model.table_logic_extensions.len()
            + model.state_machines.len()
            + 1;
        let mut tasks = Vec::with_capacity(total);
        for cu in &model.codeunits {
            tasks.push(CompileTask::Codeunit(cu));
        }
        for tl in &model.table_logics {
            tasks.push(CompileTask::TableLogic(tl));
        }
        for tle in &model.table_logic_extensions {
            tasks.push(CompileTask::TableLogicExtension(tle));
        }
        for sm in &model.state_machines {
            tasks.push(CompileTask::StateMachine(sm));
        }
        tasks.push(CompileTask::Bundle);

        let run_task = |task: &CompileTask<'_>| -> Result<BytecodeArtifactIR, String> {
            match task {
                CompileTask::Codeunit(cu) => Self::compile_codeunit_with_options(cu, include_source),
                CompileTask::TableLogic(tl) => Self::compile_tablelogic_with_options(tl, include_source),
                CompileTask::TableLogicExtension(tle) => {
                    Self::compile_tablelogic_extension_with_options(tle, include_source)
                }
                CompileTask::StateMachine(sm) => Self::compile_statemachine_with_options(sm, include_source),
                CompileTask::Bundle => Self::compile_package_bundle_with_options(package_name, model, include_source),
            }
        };

        let workers = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1)
            .min(8)
            .min(tasks.len());

        if tasks.len() < 4 || workers <= 1 {
            let mut out = Vec::with_capacity(tasks.len());
            for task in &tasks {
                out.push(run_task(task)?);
            }
            return Ok(out);
        }

        let next_idx = std::sync::atomic::AtomicUsize::new(0);
        let slots: Vec<std::sync::Mutex<Option<Result<BytecodeArtifactIR, String>>>> =
            (0..tasks.len()).map(|_| std::sync::Mutex::new(None)).collect();

        std::thread::scope(|s| {
            for _ in 0..workers {
                s.spawn(|| {
                    loop {
                        let idx = next_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        if idx >= tasks.len() {
                            break;
                        }
                        let res = run_task(&tasks[idx]);
                        if let Ok(mut guard) = slots[idx].lock() {
                            *guard = Some(res);
                        }
                    }
                });
            }
        });

        let mut out = Vec::with_capacity(tasks.len());
        for slot in slots {
            let item = slot
                .into_inner()
                .map_err(|_| "Bytecode worker lock poisoned".to_string())?
                .ok_or_else(|| "Bytecode worker did not complete task".to_string())??;
            out.push(item);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_compile_js_to_bytecode_and_envelope() {
        let js = "export function add(a, b) { return a + b; }\nexport default add;";
        let bytecode = BytecodeCompiler::compile_js_to_bytecode("math", js)
            .expect("QuickJS bytecode compilation must succeed");
        assert!(!bytecode.is_empty(), "Bytecode must not be empty");

        let artifact = BytecodeArtifactIR::new("math", "codeunit", bytecode.clone(), "fakehash");
        assert!(artifact.verify_integrity(), "CRC32 integrity must hold");

        let envelope = artifact.to_binary_envelope();
        assert_eq!(&envelope[0..4], &bosc_ir::BCBOS_MAGIC);

        let parsed = BytecodeArtifactIR::from_binary_envelope("math", "codeunit", "fakehash", &envelope)
            .expect("Envelope deserialization must succeed");
        assert_eq!(parsed.bytecode, bytecode);
        assert!(parsed.verify_integrity());
    }

    fn tablelogic_with_validation(field: &str, param: &str, old: Option<&str>, script: &str) -> TableLogicIR {
        TableLogicIR {
            name: "CustomerLogic".to_string(),
            package_name: "test".to_string(),
            target_table: "Customer".to_string(),
            sql_table_name: "customer".to_string(),
            field_validations: vec![bosc_ir::FieldValidationIR {
                field_name: field.to_string(),
                param_name: param.to_string(),
                old_param_name: old.map(|s| s.to_string()),
                script: script.to_string(),
            }],
            triggers: vec![],
            methods: vec![],
        }
    }

    #[test]
    fn validate_fn_standard_params_compile() {
        // The common form `validate creditLimit(val, oldVal) { ... }` must produce a
        // module that compiles to bytecode (regression for the field-validation P0).
        let tl = tablelogic_with_validation(
            "creditLimit",
            "val",
            Some("oldVal"),
            "if (val < 0) { throw new Error(\"negative\"); }",
        );
        let artifact = BytecodeCompiler::compile_tablelogic(&tl)
            .expect("validate(val, oldVal) must compile to bytecode");
        assert!(!artifact.bytecode.is_empty());
    }

    #[test]
    fn validate_fn_custom_and_colliding_params_compile() {
        // Author-chosen parameter names must never produce a function with duplicate
        // parameters, even when they collide with the fixed slots (rec / ctx) or repeat.
        for (param, old) in [("amount", Some("prev")), ("rec", None), ("ctx", Some("ctx")), ("val", Some("val"))] {
            let tl = tablelogic_with_validation("creditLimit", param, old, "return true;");
            let artifact = BytecodeCompiler::compile_tablelogic(&tl).unwrap_or_else(|e| {
                panic!("validate with params ({param:?}, {old:?}) must compile, got: {e}")
            });
            assert!(!artifact.bytecode.is_empty());
        }
    }

    #[test]
    fn emit_validate_fn_uses_internal_slots_and_binds_correct_values() {
        // The signature is always the four internal slots, regardless of author names.
        let out = BytecodeCompiler::emit_validate_fn("  ", "price", "rec", "ctx", "return 1;");
        assert!(out.contains("static validate_price(__rec, __val, __oldVal, __ctx)"));
        // No author name ever becomes a parameter, so no duplicate-parameter signature.
        assert!(!out.contains("(rec,"));
        assert!(!out.contains(", ctx)"));

        // The author's first param is the NEW value, the second is the OLD value —
        // even when the second name collides with a canonical slot name like `val`.
        let out2 = BytecodeCompiler::emit_validate_fn("  ", "amount", "amount", "val", "return 1;");
        assert!(out2.contains("var amount = __val;"), "first param must be new value");
        assert!(out2.contains("var val = __oldVal;"), "second param must be old value");
    }

    #[test]
    fn test_compile_tablelogic_extension_qbc_and_bundle() {
        let tle = TableLogicExtensionIR {
            name: "CustomerAuditExt".to_string(),
            package_name: "test.ext".to_string(),
            target_table: "Customer".to_string(),
            sql_table_name: "customer".to_string(),
            field_validations: vec![FieldValidationIR {
                field_name: "rating".to_string(),
                param_name: "val".to_string(),
                old_param_name: Some("oldVal".to_string()),
                script: "if (val < 0) { throw new Error('negative'); }".to_string(),
            }],
            triggers: vec![TriggerIR {
                name: "onAfterInsert".to_string(),
                params: vec!["rec".to_string(), "ctx".to_string()],
                actions: vec![],
                script: Some("ctx.log('audited insert');".to_string()),
                ..Default::default()
            }],
            methods: vec![],
        };

        let artifact = BytecodeCompiler::compile_tablelogic_extension(&tle)
            .expect("TableLogicExtensionIR must compile to bytecode");
        assert_eq!(artifact.name, "CustomerAuditExt");
        assert_eq!(artifact.object_type, "tablelogicextension");
        assert!(!artifact.bytecode.is_empty());
        assert!(artifact.verify_integrity());

        let mut model = ModelIR::default();
        model.table_logic_extensions.push(tle);
        let bundle = BytecodeCompiler::compile_package_bundle("test.ext", &model)
            .expect("Bundle compilation with TableLogicExtensionIR must succeed");
        assert!(!bundle.bytecode.is_empty());
        assert!(bundle.verify_integrity());
    }

    #[test]
    fn compile_model_artifacts_respects_include_source_and_matches_sequential() {
        let mut model = ModelIR::default();
        for i in 0..5 {
            model.codeunits.push(CodeunitIR {
                name: format!("WorkerCu{i}"),
                package_name: "test.pkg".to_string(),
                bound_table: None,
                is_exposed: false,
                is_transactional: true,
                is_pushdown: false,
                is_wasm: false,
                wasm_bytes: None,
                execution_mode: None,
                max_fuel: None,
                methods: vec![MethodIR {
                    name: "calc".to_string(),
                    is_public: true,
                    is_static: false,
                    params: vec![("x".to_string(), "Decimal".to_string())],
                    return_type: Some("Decimal".to_string()),
                    trigger_event: None,
                    annotations: vec![],
                    actions: vec![],
                    script: Some(format!("return x + {i};")),
                    is_pushdown: false,
                    is_wasm: false,
                    wasm_bytes: None,
                    ..Default::default()
                }],
            });
        }

        let compact = BytecodeCompiler::compile_model_artifacts("test.pkg", &model, false)
            .expect("parallel artifact compile without source");
        assert_eq!(compact.len(), 6);
        assert!(compact.iter().all(|a| a.source_min.is_none()));
        assert_eq!(compact.last().map(|a| a.object_type.as_str()), Some("bundle"));

        let with_src = BytecodeCompiler::compile_model_artifacts("test.pkg", &model, true)
            .expect("parallel artifact compile with source");
        assert_eq!(with_src.len(), 6);
        assert!(with_src.iter().all(|a| a.source_min.is_some()));

        for (i, cu) in model.codeunits.iter().enumerate() {
            let seq = BytecodeCompiler::compile_codeunit_with_options(cu, false).expect("seq compile");
            assert_eq!(compact[i].name, seq.name);
            assert_eq!(compact[i].source_hash, seq.source_hash);
            assert_eq!(compact[i].crc32, seq.crc32);
            assert_eq!(compact[i].bytecode, seq.bytecode);
        }
    }

    #[test]
    fn compile_js_to_bytecode_with_minimal_context_handles_regex_and_esm() {
        let js = r#"export function check(code) { return /^[A-Z0-9_-]+$/.test(code); }"#;
        let bytes = BytecodeCompiler::compile_js_to_bytecode("test.regex", js)
            .expect("regex ESM module compiles with minimal Context::custom");
        assert!(!bytes.is_empty());
    }
}
