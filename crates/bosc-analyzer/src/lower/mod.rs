use bosc_ir::*;
use bosc_syntax::ast::*;
use crate::{AnalyzerError, SemanticAnalyzer, page_check, property_text};
use crate::diagnostics::{permission_set_diagnostics, sift_advice};
use std::collections::{HashMap, HashSet};

mod table;
mod codeunit;
mod objects;
mod sql_expr;

fn tag_triggers_file(triggers: &mut [TriggerIR], file: Option<&str>) {
    if let Some(f) = file {
        for t in triggers.iter_mut() {
            if t.source_file.is_none() {
                t.source_file = Some(f.to_string());
            }
        }
    }
}

fn tag_methods_file(methods: &mut [MethodIR], file: Option<&str>) {
    if let Some(f) = file {
        for m in methods.iter_mut() {
            if m.source_file.is_none() {
                m.source_file = Some(f.to_string());
            }
        }
    }
}


impl SemanticAnalyzer {
    pub fn new(package_name: &str) -> Self {
        Self {
            package_name: package_name.to_string(),
        }
    }

    /// Fails only on a fatal lowering error (`AnalyzerError`); script, page, and structural `Error`
    /// diagnostics stay on the returned model. Deploy and package builds must use
    /// [`SemanticAnalyzer::compile_for_publish`] / [`SemanticAnalyzer::compile_sources_for_publish`] instead.
    pub fn analyze_and_lower(&self, program: &Program) -> Result<ModelIR, AnalyzerError> {
        let (model, first_fatal) = self.lower_units_internal(&[(None, program)], &[], false, false);
        if let Some(err) = first_fatal {
            Err(err)
        } else {
            Ok(model)
        }
    }

    /// Total, error-recovering lowering of a single parsed program for LSP, `bosc check`, and Studio.
    pub fn lower_recovering(&self, program: &Program) -> ModelIR {
        self.lower_units_internal(&[(None, program)], &[], false, false).0
    }

    /// Closed-catalog lowering with closed-catalog page checks, for the publish gate.
    pub(crate) fn lower_units_publish(
        &self,
        units: &[(Option<&str>, &Program)],
        dep_models: &[ModelIR],
    ) -> (ModelIR, Option<AnalyzerError>) {
        self.lower_units_internal(units, dep_models, true, true)
    }

    /// Total, error-recovering lowering across multiple source units with dependency catalog context.
    pub fn lower_units_recovering(
        &self,
        units: &[(Option<&str>, &Program)],
        dep_models: &[ModelIR],
    ) -> ModelIR {
        self.lower_units_internal(units, dep_models, !dep_models.is_empty(), false).0
    }

    /// Multi-unit recovering lowering where the caller explicitly controls whether the catalog is closed
    /// (true when all `bos.json` dependencies have been loaded).
    pub fn lower_units_with_catalog(
        &self,
        units: &[(Option<&str>, &Program)],
        dep_models: &[ModelIR],
        closed_catalog: bool,
    ) -> ModelIR {
        self.lower_units_internal(units, dep_models, closed_catalog, false).0
    }

    fn tag_unit_diags(diags: &mut [CompilerDiagnosticIR], file: Option<&str>) {
        if let Some(f) = file {
            for d in diags.iter_mut() {
                if d.file.is_none() {
                    d.file = Some(f.to_string());
                }
            }
        }
    }

    fn lower_units_internal(
        &self,
        units: &[(Option<&str>, &Program)],
        dep_models: &[ModelIR],
        closed_catalog: bool,
        closed_page_checks: bool,
    ) -> (ModelIR, Option<AnalyzerError>) {
        let mut first_fatal: Option<AnalyzerError> = None;
        let mut tables = Vec::new();
        let mut table_files: HashMap<String, Option<String>> = HashMap::new();
        let mut table_extensions = Vec::new();
        let mut table_idx: HashMap<String, usize> = HashMap::new();
        let mut table_decimals: HashMap<String, HashSet<String>> = HashMap::new();
        let mut diagnostics: Vec<CompilerDiagnosticIR> = Vec::new();

        // Cross-unit & dependency catalogs for structural checks
        let mut ext_interfaces: HashMap<String, Vec<(String, usize)>> = HashMap::new();
        let mut ext_codeunits: HashMap<String, Vec<String>> = HashMap::new();
        let mut ext_enums: HashMap<String, Option<String>> = HashMap::new();
        let mut ext_table_fields: HashMap<String, HashSet<String>> = HashMap::new();

        for dep in dep_models {
            for t in &dep.tables {
                let key = t.name.to_ascii_lowercase();
                let decs = table_decimals.entry(key.clone()).or_default();
                let flds = ext_table_fields.entry(key).or_default();
                for col in &t.columns {
                    let ty = col.sql_type.to_ascii_uppercase();
                    if ty.starts_with("NUMERIC") || ty.starts_with("DECIMAL") {
                        decs.insert(col.name.clone());
                    }
                    flds.insert(col.name.to_ascii_lowercase());
                }
                for ff in &t.flow_fields {
                    flds.insert(ff.name.to_ascii_lowercase());
                }
            }
            for ext in &dep.table_extensions {
                let key = ext.target_table.to_ascii_lowercase();
                let decs = table_decimals.entry(key.clone()).or_default();
                let flds = ext_table_fields.entry(key).or_default();
                for col in &ext.added_columns {
                    let ty = col.sql_type.to_ascii_uppercase();
                    if ty.starts_with("NUMERIC") || ty.starts_with("DECIMAL") {
                        decs.insert(col.name.clone());
                    }
                    flds.insert(col.name.to_ascii_lowercase());
                }
            }
            for iface in &dep.interfaces {
                ext_interfaces.insert(
                    iface.name.to_ascii_lowercase(),
                    iface.methods.iter().map(|m| (m.name.clone(), m.params.len())).collect(),
                );
            }
            for cu in &dep.codeunits {
                ext_codeunits.insert(
                    cu.name.to_ascii_lowercase(),
                    cu.methods.iter().map(|m| m.name.clone()).collect(),
                );
            }
            for en in &dep.enums {
                ext_enums.insert(en.name.to_ascii_lowercase(), en.implements_interface.clone());
            }
        }

        // Pre-index interfaces/codeunits/enums across all local units so cross-file checks work.
        for (_, prog) in units {
            for item in &prog.items {
                match item {
                    Item::Interface(iface) => {
                        ext_interfaces.insert(
                            iface.name.to_ascii_lowercase(),
                            iface.methods.iter().map(|m| (m.name.clone(), m.params.len())).collect(),
                        );
                    }
                    Item::Codeunit(cu) => {
                        ext_codeunits.insert(
                            cu.name.to_ascii_lowercase(),
                            cu.methods.iter().map(|m| m.name.clone()).collect(),
                        );
                    }
                    Item::Enum(en) => {
                        ext_enums.insert(en.name.to_ascii_lowercase(), en.implements_interface.clone());
                    }
                    _ => {}
                }
            }
        }

        // Pass 1: Tables
        for (unit_file, program) in units {
            let mut unit_diags = Vec::new();
            for item in &program.items {
                if let Item::Table(t) = item {
                    let mut tbl = self.lower_table_recovering(t, &mut unit_diags, &mut first_fatal);
                    tag_triggers_file(&mut tbl.triggers, *unit_file);
                    let key = tbl.name.to_ascii_lowercase();
                    let decs = table_decimals.entry(key.clone()).or_default();
                    let flds = ext_table_fields.entry(key.clone()).or_default();
                    for col in &tbl.columns {
                        let ty = col.sql_type.to_ascii_uppercase();
                        if ty.starts_with("NUMERIC") || ty.starts_with("DECIMAL") {
                            decs.insert(col.name.clone());
                        }
                        flds.insert(col.name.to_ascii_lowercase());
                    }
                    for ff in &tbl.flow_fields {
                        flds.insert(ff.name.to_ascii_lowercase());
                    }
                    table_idx.entry(key.clone()).or_insert(tables.len());
                    table_files.entry(key).or_insert_with(|| unit_file.map(str::to_string));
                    tables.push(tbl);
                }
            }
            Self::tag_unit_diags(&mut unit_diags, *unit_file);
            diagnostics.extend(unit_diags);
        }

        // Pass 2: TableExtensions
        for (unit_file, program) in units {
            let mut unit_diags = Vec::new();
            for item in &program.items {
                if let Item::TableExtension(ext) = item {
                    let ext_ir = self.lower_table_extension_recovering(ext, &mut unit_diags, &mut first_fatal);
                    let target_key = ext.target_table.to_ascii_lowercase();
                    let decs = table_decimals.entry(target_key.clone()).or_default();
                    let flds = ext_table_fields.entry(target_key.clone()).or_default();
                    for col in &ext_ir.added_columns {
                        let ty = col.sql_type.to_ascii_uppercase();
                        if ty.starts_with("NUMERIC") || ty.starts_with("DECIMAL") {
                            decs.insert(col.name.clone());
                        }
                        flds.insert(col.name.to_ascii_lowercase());
                    }
                    if let Some(&idx) = table_idx.get(&target_key) {
                        let target = &mut tables[idx];
                        for f in &ext.fields {
                            target.columns.push(self.lower_field_recovering(f, &mut first_fatal, &mut unit_diags));
                        }
                        for k in &ext.keys {
                            target.indexes.push(table::lower_secondary_key(&target.sql_table_name, k));
                        }
                    }
                    table_extensions.push(ext_ir);
                }
            }
            Self::tag_unit_diags(&mut unit_diags, *unit_file);
            diagnostics.extend(unit_diags);
        }

        let mut state_machines = Vec::new();
        let mut state_machine_extensions = Vec::new();
        let mut codeunits = Vec::new();
        let mut interfaces = Vec::new();
        let mut enums = Vec::new();
        let mut enum_extensions = Vec::new();
        let mut permission_sets = Vec::new();
        let mut permission_set_files: Vec<Option<String>> = Vec::new();
        let mut views = Vec::new();
        let mut queries = Vec::new();
        let mut pages = Vec::new();
        let mut page_extensions = Vec::new();
        let mut reports = Vec::new();
        let mut report_files: Vec<Option<String>> = Vec::new();
        let mut report_extensions = Vec::new();
        let mut custom_metadata = Vec::new();
        let mut menus = Vec::new();
        let mut jobs = Vec::new();
        let mut wasm_plugins = Vec::new();
        let mut table_logics = Vec::new();
        let mut table_logic_extensions = Vec::new();

        for (unit_file, program) in units {
            let mut unit_diags = Vec::new();
            let mut structural = self.collect_structural_diagnostics_with_catalog(
                program,
                &ext_table_fields,
                &ext_interfaces,
                &ext_codeunits,
                &ext_enums,
                closed_catalog,
            );
            unit_diags.append(&mut structural);

            for item in &program.items {
                match item {
                    Item::Table(_) | Item::TableExtension(_) => {}
                    Item::TableLogic(tl) => {
                        match self.lower_table_logic_with_context(tl, &table_decimals, &mut unit_diags) {
                            Ok(mut ir) => {
                                tag_triggers_file(&mut ir.triggers, *unit_file);
                                tag_methods_file(&mut ir.methods, *unit_file);
                                table_logics.push(ir);
                            }
                            Err(e) => table::record_lowering_error(&mut first_fatal, &mut unit_diags, e, tl.span, tl.name.len()),
                        }
                    }
                    Item::TableLogicExtension(tle) => {
                        match self.lower_table_logic_extension_with_context(tle, &table_decimals, &mut unit_diags) {
                            Ok(mut ir) => {
                                tag_triggers_file(&mut ir.triggers, *unit_file);
                                tag_methods_file(&mut ir.methods, *unit_file);
                                table_logic_extensions.push(ir);
                            }
                            Err(e) => table::record_lowering_error(&mut first_fatal, &mut unit_diags, e, tle.span, tle.name.len()),
                        }
                    }
                    Item::StateMachine(sm) => {
                        match self.lower_state_machine_with_context(sm, &table_decimals, &mut unit_diags) {
                            Ok(ir) => state_machines.push(ir),
                            Err(e) => table::record_lowering_error(&mut first_fatal, &mut unit_diags, e, sm.span, sm.name.len()),
                        }
                    }
                    Item::StateMachineExtension(sme) => {
                        match self.lower_state_machine_extension_with_context(sme, &mut unit_diags) {
                            Ok(ir) => state_machine_extensions.push(ir),
                            Err(e) => table::record_lowering_error(&mut first_fatal, &mut unit_diags, e, sme.span, sme.name.len()),
                        }
                    }
                    Item::Codeunit(cu) => {
                        match self.lower_codeunit_with_context(cu, &table_decimals, &mut unit_diags) {
                            Ok(mut ir) => {
                                tag_methods_file(&mut ir.methods, *unit_file);
                                codeunits.push(ir);
                            }
                            Err(e) => table::record_lowering_error(&mut first_fatal, &mut unit_diags, e, cu.span, cu.name.len()),
                        }
                    }
                    Item::Interface(iface) => match self.lower_interface(iface) {
                        Ok(ir) => interfaces.push(ir),
                        Err(e) => table::record_lowering_error(&mut first_fatal, &mut unit_diags, e, iface.span, iface.name.len()),
                    },
                    Item::Enum(e) => match self.lower_enum(e) {
                        Ok(ir) => enums.push(ir),
                        Err(err) => table::record_lowering_error(&mut first_fatal, &mut unit_diags, err, e.span, e.name.len()),
                    },
                    Item::EnumExtension(ee) => match self.lower_enum_extension(ee) {
                        Ok(ir) => enum_extensions.push(ir),
                        Err(err) => table::record_lowering_error(&mut first_fatal, &mut unit_diags, err, ee.span, ee.name.len()),
                    },
                    Item::PermissionSet(ps) => match self.lower_permission_set(ps) {
                        Ok(ir) => {
                            permission_sets.push(ir);
                            permission_set_files.push(unit_file.map(str::to_string));
                        }
                        Err(e) => table::record_lowering_error(&mut first_fatal, &mut unit_diags, e, ps.span, ps.name.len()),
                    },
                    Item::View(v) => match self.lower_view(v) {
                        Ok(ir) => views.push(ir),
                        Err(e) => table::record_lowering_error(&mut first_fatal, &mut unit_diags, e, v.span, v.name.len()),
                    },
                    Item::Query(q) => match self.lower_query(q) {
                        Ok(ir) => queries.push(ir),
                        Err(e) => table::record_lowering_error(&mut first_fatal, &mut unit_diags, e, q.span, q.name.len()),
                    },
                    Item::Page(p) => {
                        let mut ir = self.lower_page_with_context(p, &table_decimals, &mut unit_diags);
                        tag_triggers_file(&mut ir.triggers, *unit_file);
                        pages.push(ir);
                    }
                    Item::PageExtension(pe) => {
                        page_extensions.push(self.lower_page_extension_with_context(pe, &HashSet::new(), &mut unit_diags));
                    }
                    Item::Report(r) => match self.lower_report_with_context(r, &table_decimals, &mut unit_diags) {
                        Ok(mut ir) => {
                            tag_triggers_file(&mut ir.triggers, *unit_file);
                            reports.push(ir);
                            report_files.push(unit_file.map(str::to_string));
                        }
                        Err(e) => table::record_lowering_error(&mut first_fatal, &mut unit_diags, e, r.span, r.name.len()),
                    },
                    Item::ReportExtension(re) => match self.lower_report_extension_with_context(re, &mut unit_diags) {
                        Ok(mut ir) => {
                            tag_triggers_file(&mut ir.triggers, *unit_file);
                            report_extensions.push(ir);
                        }
                        Err(e) => table::record_lowering_error(&mut first_fatal, &mut unit_diags, e, re.span, re.name.len()),
                    },
                    Item::CustomMetadata(cm) => {
                        custom_metadata.push(self.lower_custom_metadata_recovering(cm, &mut unit_diags, &mut first_fatal));
                    }
                    Item::Menu(m) => menus.push(self.lower_menu(m)),
                    Item::Job(job) => jobs.push(self.lower_job(job)),
                    Item::WasmPlugin(plugin) => wasm_plugins.push(self.lower_wasm_plugin(plugin)),
                }
            }
            Self::tag_unit_diags(&mut unit_diags, *unit_file);
            diagnostics.extend(unit_diags);
        }

        // O(1) extension merging via index maps
        let sm_idx: HashMap<String, usize> = state_machines
            .iter()
            .enumerate()
            .map(|(i, sm)| (sm.name.to_ascii_lowercase(), i))
            .collect();
        for sme in &state_machine_extensions {
            if let Some(&idx) = sm_idx.get(&sme.target_state_machine.to_ascii_lowercase()) {
                let target_sm = &mut state_machines[idx];
                let mut seen: HashSet<String> = target_sm.states.iter().map(|s| s.name.to_ascii_lowercase()).collect();
                for st in &sme.states {
                    if seen.insert(st.name.to_ascii_lowercase()) {
                        target_sm.states.push(st.clone());
                    }
                }
                for tr in &sme.transitions {
                    target_sm.transitions.push(tr.clone());
                }
            }
        }

        let enum_idx: HashMap<String, usize> = enums
            .iter()
            .enumerate()
            .map(|(i, en)| (en.name.to_ascii_lowercase(), i))
            .collect();
        for ee in &enum_extensions {
            if let Some(&idx) = enum_idx.get(&ee.target_enum.to_ascii_lowercase()) {
                let target_en = &mut enums[idx];
                let mut seen: HashSet<String> = target_en.members.iter().map(|m| m.name.to_ascii_lowercase()).collect();
                for mem in &ee.members {
                    if seen.insert(mem.name.to_ascii_lowercase()) {
                        target_en.members.push(mem.clone());
                    }
                }
            }
        }

        for report in &mut reports {
            let source_name = {
                let Some(item) = report.data_items.first() else { continue };
                if !item.columns.is_empty() {
                    continue;
                }
                item.source_name.clone()
            };
            let Some(&idx) = table_idx.get(&source_name.to_ascii_lowercase()) else {
                continue;
            };
            let table = &tables[idx];
            let columns = table
                .columns
                .iter()
                .filter(|column| !column.name.starts_with('_') && !column.sql_name.starts_with('_'))
                .map(|column| ReportColumnIR {
                    name: column.name.clone(),
                    source_expr: column.name.clone(),
                    caption: if column.caption.is_empty() { None } else { Some(column.caption.clone()) },
                    ..Default::default()
                })
                .collect();
            if let Some(item) = report.data_items.first_mut() {
                item.columns = columns;
            }
        }

        for tl in &table_logics {
            if let Some(&idx) = table_idx.get(&tl.target_table.to_ascii_lowercase()) {
                let target = &mut tables[idx];
                for trg in &tl.triggers {
                    target.triggers.push(trg.clone());
                }
                for fv in &tl.field_validations {
                    let trg_name = format!("onValidate_{}", to_snake_case(&fv.field_name));
                    target.triggers.push(TriggerIR {
                        name: trg_name,
                        params: vec![fv.param_name.clone()],
                        actions: Vec::new(),
                        script: Some(fv.script.clone()),
                        ..Default::default()
                    });
                }
            }
        }

        for tle in &table_logic_extensions {
            if let Some(&idx) = table_idx.get(&tle.target_table.to_ascii_lowercase()) {
                let target = &mut tables[idx];
                for trg in &tle.triggers {
                    target.triggers.push(trg.clone());
                }
                for fv in &tle.field_validations {
                    let trg_name = format!("onValidate_{}", to_snake_case(&fv.field_name));
                    target.triggers.push(TriggerIR {
                        name: trg_name,
                        params: vec![fv.param_name.clone()],
                        actions: Vec::new(),
                        script: Some(fv.script.clone()),
                        ..Default::default()
                    });
                }
            }
        }

        let mut sift_diags = sift_advice(&tables);
        for d in &mut sift_diags {
            for t in &tables {
                if d.message.contains(&format!("'{}'", t.name)) {
                    if let Some(Some(f)) = table_files.get(&t.name.to_ascii_lowercase()) {
                        d.file = Some(f.clone());
                    }
                }
            }
        }
        diagnostics.extend(sift_diags);

        let all_catalog_tables: Vec<&TableIR> = tables
            .iter()
            .chain(dep_models.iter().flat_map(|m| m.tables.iter()))
            .collect();
        for (idx, ps) in permission_sets.iter().enumerate() {
            let mut ps_diags = permission_set_diagnostics(&all_catalog_tables, std::slice::from_ref(ps));
            let file = permission_set_files.get(idx).and_then(|f| f.as_deref());
            Self::tag_unit_diags(&mut ps_diags, file);
            diagnostics.extend(ps_diags);
        }

        let mut model = ModelIR {
            package_name: self.package_name.clone(),
            tables,
            table_logics,
            table_extensions,
            table_logic_extensions,
            state_machines,
            state_machine_extensions,
            codeunits,
            interfaces,
            enums,
            enum_extensions,
            permission_sets,
            views,
            queries,
            pages,
            page_extensions,
            reports,
            report_extensions,
            custom_metadata,
            menus,
            jobs,
            wasm_plugins,
            diagnostics,
        };

        let mut extra_diags = Vec::new();
        {
            let mut catalog_models: Vec<&ModelIR> = Vec::with_capacity(1 + dep_models.len());
            catalog_models.push(&model);
            catalog_models.extend(dep_models.iter());
            let catalog = if closed_catalog {
                crate::page_resolver::ModelCatalog::new(catalog_models).closed()
            } else {
                crate::page_resolver::ModelCatalog::new(catalog_models)
            };

            let dep_refs: Vec<&ModelIR> = dep_models.iter().collect();
            if closed_page_checks {
                extra_diags.extend(page_check::check_pages_units_closed(units, &model, &dep_refs));
            } else {
                extra_diags.extend(page_check::check_pages_units_with_catalog(units, &model, &dep_refs));
            }

            let report_resolver = crate::report_resolver::ReportResolver::new(&catalog, &self.package_name);
            for (idx, rep) in model.reports.iter().enumerate() {
                let exts: Vec<ReportExtensionIR> = model
                    .report_extensions
                    .iter()
                    .filter(|re| re.target_report.eq_ignore_ascii_case(&rep.name))
                    .cloned()
                    .collect();
                let mut outcome = report_resolver.resolve_and_compile(rep, &exts);
                let file = report_files.get(idx).and_then(|f| f.as_deref());
                Self::tag_unit_diags(&mut outcome.diagnostics, file);
                extra_diags.extend(outcome.diagnostics);
            }
        }
        model.diagnostics.extend(extra_diags);

        (model, first_fatal)
    }

    pub fn collect_diagnostics(&self, program: &Program) -> Vec<CompilerDiagnosticIR> {
        self.lower_recovering(program).diagnostics
    }

    pub(super) fn collect_structural_diagnostics_with_catalog(
        &self,
        program: &Program,
        extra_table_fields: &HashMap<String, HashSet<String>>,
        extra_interfaces: &HashMap<String, Vec<(String, usize)>>,
        extra_codeunits: &HashMap<String, Vec<String>>,
        extra_enums: &HashMap<String, Option<String>>,
        closed_catalog: bool,
    ) -> Vec<CompilerDiagnosticIR> {
        let mut diags = Vec::new();

        let mut interfaces: HashMap<String, Vec<(String, usize)>> = extra_interfaces.clone();
        for it in &program.items {
            if let Item::Interface(iface) = it {
                interfaces.insert(
                    iface.name.to_ascii_lowercase(),
                    iface.methods.iter().map(|m| (m.name.clone(), m.params.len())).collect(),
                );
            }
        }
        let mut codeunits: HashMap<String, Vec<String>> = extra_codeunits.clone();
        for it in &program.items {
            if let Item::Codeunit(cu) = it {
                codeunits.insert(
                    cu.name.to_ascii_lowercase(),
                    cu.methods.iter().map(|m| m.name.clone()).collect(),
                );
            }
        }
        let mut enums_in_prog: HashMap<String, Option<String>> = extra_enums.clone();
        for it in &program.items {
            if let Item::Enum(en) = it {
                enums_in_prog.insert(en.name.to_ascii_lowercase(), en.implements_interface.clone());
            }
        }

        let mut table_field_sets = extra_table_fields.clone();
        for item in &program.items {
            if let Item::Table(t) = item {
                let set = table_field_sets.entry(t.name.to_ascii_lowercase()).or_default();
                for f in &t.fields {
                    set.insert(f.name.to_ascii_lowercase());
                }
            }
        }
        for item in &program.items {
            if let Item::TableExtension(ext) = item {
                if let Some(set) = table_field_sets.get_mut(&ext.target_table.to_ascii_lowercase()) {
                    for f in &ext.fields {
                        set.insert(f.name.to_ascii_lowercase());
                    }
                }
            }
        }

        for item in &program.items {
            for ann in item.annotations() {
                if let Some(d) = validate_annotation_diag(ann, item.span(), item.name()) {
                    diags.push(d);
                }
            }
            match item {
                Item::Table(t) => {
                    let mut seen_fields = HashSet::with_capacity(t.fields.len());
                    for f in &t.fields {
                        let lower = f.name.to_ascii_lowercase();
                        if !seen_fields.insert(lower) {
                            diags.push(CompilerDiagnosticIR {
                                severity: DiagnosticSeverity::Error,
                                code: diag_codes::DUPLICATE_FIELD.to_string(),
                                message: format!("Duplicate field '{}' in table '{}'", f.name, t.name),
                                line: f.span.line as usize,
                                column: f.span.column as usize,
                                end_line: f.span.line as usize,
                                end_column: f.span.column as usize + f.name.len(),
                                hint: Some(format!("Rename or remove the duplicate '{}' field declaration.", f.name)),
                                ..Default::default()
                            });
                        }
                        check_field_cross_refs(&t.name, f, &table_field_sets, closed_catalog, &mut diags);
                    }

                    if !t.fields.is_empty() && t.primary_key.is_empty() {
                        diags.push(CompilerDiagnosticIR {
                            severity: DiagnosticSeverity::Warning,
                            code: diag_codes::MISSING_PRIMARY_KEY.to_string(),
                            message: format!("Table '{}' does not declare an explicit primaryKey(...)", t.name),
                            line: t.span.line as usize,
                            column: t.span.column as usize,
                            end_line: t.span.line as usize,
                            end_column: t.span.column as usize + t.name.len() + 6,
                            hint: Some("Add `primaryKey(id);` inside the table body.".to_string()),
                            ..Default::default()
                        });
                    }

                    for pk in &t.primary_key {
                        if !seen_fields.contains(&pk.to_ascii_lowercase()) {
                            diags.push(CompilerDiagnosticIR {
                                severity: DiagnosticSeverity::Error,
                                code: diag_codes::UNKNOWN_PK_COLUMN.to_string(),
                                message: format!("Primary key column '{}' is not defined as a field on table '{}'", pk, t.name),
                                line: t.span.line as usize,
                                column: t.span.column as usize,
                                end_line: t.span.line as usize,
                                end_column: t.span.column as usize + t.name.len() + 6,
                                hint: Some(format!("Declare `{}: UUID = auto();` or update `primaryKey(...)`.", pk)),
                                ..Default::default()
                            });
                        }
                    }

                    for k in &t.keys {
                        for col in &k.fields {
                            if !seen_fields.contains(&col.to_ascii_lowercase()) {
                                diags.push(CompilerDiagnosticIR {
                                    severity: DiagnosticSeverity::Error,
                                    code: diag_codes::UNKNOWN_KEY_COLUMN.to_string(),
                                    message: format!("Secondary key column '{}' does not exist on table '{}'", col, t.name),
                                    line: k.span.line as usize,
                                    column: k.span.column as usize,
                                    end_line: k.span.line as usize,
                                    end_column: k.span.column as usize + col.len() + 5,
                                    hint: Some(format!("Ensure '{}' matches one of the declared field names.", col)),
                                    ..Default::default()
                                });
                            }
                        }
                    }

                    for fg in &t.field_groups {
                        for col in &fg.fields {
                            if !seen_fields.contains(&col.to_ascii_lowercase()) {
                                diags.push(CompilerDiagnosticIR {
                                    severity: DiagnosticSeverity::Error,
                                    code: diag_codes::UNKNOWN_FIELDGROUP_COLUMN.to_string(),
                                    message: format!(
                                        "FieldGroup '{}' references unknown field '{}' on table '{}'",
                                        fg.name, col, t.name
                                    ),
                                    line: fg.span.line as usize,
                                    column: fg.span.column as usize,
                                    end_line: fg.span.line as usize,
                                    end_column: fg.span.column as usize + col.len() + 10,
                                    hint: Some(format!("Ensure '{}' is declared as a field on table '{}'.", col, t.name)),
                                    ..Default::default()
                                });
                            }
                        }
                    }

                    let is_document = t.properties.iter().any(|p| {
                        p.name == "tableType" && matches!(&p.value, Expr::Ident(s) | Expr::StringLit(s) if s.eq_ignore_ascii_case("Document"))
                    });
                    if is_document && !seen_fields.contains("status") {
                        diags.push(CompilerDiagnosticIR {
                            severity: DiagnosticSeverity::Warning,
                            code: diag_codes::DOCUMENT_MISSING_STATUS.to_string(),
                            message: format!("Document table '{}' should include a 'status' field for lifecycle state tracking", t.name),
                            line: t.span.line as usize,
                            column: t.span.column as usize,
                            end_line: t.span.line as usize,
                            end_column: t.span.column as usize + t.name.len() + 6,
                            hint: Some("Add `status: String(20) = \"Draft\";` to track document state.".to_string()),
                            ..Default::default()
                        });
                    }
                }
                Item::TableExtension(ext) => {
                    for f in &ext.fields {
                        check_field_cross_refs(&ext.target_table, f, &table_field_sets, closed_catalog, &mut diags);
                    }
                    if let Some(target_fields) = table_field_sets.get(&ext.target_table.to_ascii_lowercase()) {
                        for k in &ext.keys {
                            for col in &k.fields {
                                if !target_fields.contains(&col.to_ascii_lowercase()) {
                                    diags.push(CompilerDiagnosticIR {
                                        severity: DiagnosticSeverity::Error,
                                        code: diag_codes::UNKNOWN_KEY_COLUMN.to_string(),
                                        message: format!(
                                            "Secondary key column '{}' does not exist on table '{}' or extension '{}'",
                                            col, ext.target_table, ext.name
                                        ),
                                        line: k.span.line as usize,
                                        column: k.span.column as usize,
                                        end_line: k.span.line as usize,
                                        end_column: k.span.column as usize + col.len() + 5,
                                        hint: Some(format!("Ensure '{}' matches a declared field on '{}'.", col, ext.target_table)),
                                        ..Default::default()
                                    });
                                }
                            }
                        }
                    }
                }
                Item::TableLogic(tl) => {
                    for m in &tl.methods {
                        for ann in &m.annotations {
                            if let Some(d) = validate_annotation_diag(ann, m.span, &m.name) {
                                diags.push(d);
                            }
                        }
                    }
                }
                Item::TableLogicExtension(tle) => {
                    for m in &tle.methods {
                        for ann in &m.annotations {
                            if let Some(d) = validate_annotation_diag(ann, m.span, &m.name) {
                                diags.push(d);
                            }
                        }
                    }
                }
                Item::Codeunit(cu) => {
                    let mut seen_methods = HashSet::with_capacity(cu.methods.len());
                    for m in &cu.methods {
                        for ann in &m.annotations {
                            if let Some(d) = validate_annotation_diag(ann, m.span, &m.name) {
                                diags.push(d);
                            }
                        }
                        if !seen_methods.insert(m.name.to_ascii_lowercase()) {
                            diags.push(CompilerDiagnosticIR {
                                severity: DiagnosticSeverity::Error,
                                code: diag_codes::DUPLICATE_PROCEDURE.to_string(),
                                message: format!("Duplicate procedure '{}' in codeunit '{}'", m.name, cu.name),
                                line: m.span.line as usize,
                                column: m.span.column as usize,
                                end_line: m.span.line as usize,
                                end_column: m.span.column as usize + m.name.len(),
                                hint: Some("Each procedure in a codeunit must have a unique name.".to_string()),
                                ..Default::default()
                            });
                        }
                    }
                    let implemented_iface = cu
                        .annotations
                        .iter()
                        .find_map(|a| a.strip_prefix("implements:").map(|s| s.to_string()))
                        .or_else(|| {
                            cu.properties
                                .iter()
                                .find(|p| p.name == "implements")
                                .and_then(|p| property_text(&p.value))
                        });
                    if let Some(ref iface_name) = implemented_iface {
                        if let Some(iface_methods) = interfaces.get(&iface_name.to_ascii_lowercase()) {
                            for (sig_name, sig_arity) in iface_methods {
                                let impl_m = cu.methods.iter().find(|m| m.name.eq_ignore_ascii_case(sig_name));
                                match impl_m {
                                    None => {
                                        diags.push(CompilerDiagnosticIR {
                                            severity: DiagnosticSeverity::Error,
                                            code: diag_codes::INTERFACE_METHOD_MISSING.to_string(),
                                            message: format!(
                                                "Codeunit '{}' implements interface '{}' but is missing method '{}'",
                                                cu.name, iface_name, sig_name
                                            ),
                                            line: cu.span.line as usize,
                                            column: cu.span.column as usize,
                                            end_line: cu.span.line as usize,
                                            end_column: cu.span.column as usize + cu.name.len() + 9,
                                            hint: Some(format!("Implement `procedure {}(...)` on codeunit '{}'.", sig_name, cu.name)),
                                            ..Default::default()
                                        });
                                    }
                                    Some(m) => {
                                        let cu_len = m.params.len();
                                        let trailing_ctx = m.params.last().map(|p| p.name == "ctx").unwrap_or(false);
                                        if cu_len != *sig_arity && !(trailing_ctx && cu_len == *sig_arity + 1) {
                                            diags.push(CompilerDiagnosticIR {
                                                severity: DiagnosticSeverity::Error,
                                                code: diag_codes::ENUM_CODEUNIT_MISSING_METHOD.to_string(),
                                                message: format!(
                                                    "Codeunit '{}' method '{}' has {} parameter(s), expected {} to match interface '{}'",
                                                    cu.name, m.name, cu_len, sig_arity, iface_name
                                                ),
                                                line: m.span.line as usize,
                                                column: m.span.column as usize,
                                                end_line: m.span.line as usize,
                                                end_column: m.span.column as usize + m.name.len(),
                                                hint: Some(format!(
                                                    "Match the parameter count ({}) declared on interface '{}.{}'.",
                                                    sig_arity, iface_name, sig_name
                                                )),
                                                ..Default::default()
                                            });
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                Item::Enum(en) => {
                    if let Some(ref iface_name) = en.implements_interface {
                        if let Some(iface_methods) = interfaces.get(&iface_name.to_ascii_lowercase()) {
                            for mem in &en.members {
                                if let Some(ref cu_name) = mem.bound_codeunit {
                                    if let Some(cu_methods) = codeunits.get(&cu_name.to_ascii_lowercase()) {
                                        for (sig_name, _) in iface_methods {
                                            if !cu_methods.iter().any(|m| m.eq_ignore_ascii_case(sig_name)) {
                                                diags.push(CompilerDiagnosticIR {
                                                    severity: DiagnosticSeverity::Error,
                                                    code: diag_codes::ENUM_CODEUNIT_MISSING_METHOD.to_string(),
                                                    message: format!(
                                                        "Enum '{}' member '{}' binds codeunit '{}' which does not implement method '{}' of interface '{}'",
                                                        en.name, mem.name, cu_name, sig_name, iface_name
                                                    ),
                                                    line: mem.span.line as usize,
                                                    column: mem.span.column as usize,
                                                    end_line: mem.span.line as usize,
                                                    end_column: mem.span.column as usize + mem.name.len(),
                                                    hint: Some(format!(
                                                        "Add `procedure {}(...)` to codeunit '{}' to satisfy interface '{}'.",
                                                        sig_name, cu_name, iface_name
                                                    )),
                                                    ..Default::default()
                                                });
                                            }
                                        }
                                    } else if !codeunits.is_empty() {
                                        diags.push(CompilerDiagnosticIR {
                                            severity: DiagnosticSeverity::Error,
                                            code: diag_codes::ENUM_UNKNOWN_CODEUNIT.to_string(),
                                            message: format!(
                                                "Enum '{}' member '{}' binds unknown codeunit '{}' for interface '{}'",
                                                en.name, mem.name, cu_name, iface_name
                                            ),
                                            line: mem.span.line as usize,
                                            column: mem.span.column as usize,
                                            end_line: mem.span.line as usize,
                                            end_column: mem.span.column as usize + mem.name.len(),
                                            hint: Some(format!(
                                                "Declare `codeunit {} implements {} {{ ... }}`.",
                                                cu_name, iface_name
                                            )),
                                            ..Default::default()
                                        });
                                    }
                                }
                            }
                        }
                    }
                }
                Item::EnumExtension(ee) => {
                    if let Some(Some(iface_name)) = enums_in_prog.get(&ee.target_enum.to_ascii_lowercase()) {
                        if let Some(iface_methods) = interfaces.get(&iface_name.to_ascii_lowercase()) {
                            for mem in &ee.members {
                                if let Some(ref cu_name) = mem.bound_codeunit {
                                    if let Some(cu_methods) = codeunits.get(&cu_name.to_ascii_lowercase()) {
                                        for (sig_name, _) in iface_methods {
                                            if !cu_methods.iter().any(|m| m.eq_ignore_ascii_case(sig_name)) {
                                                diags.push(CompilerDiagnosticIR {
                                                    severity: DiagnosticSeverity::Error,
                                                    code: diag_codes::ENUM_CODEUNIT_MISSING_METHOD.to_string(),
                                                    message: format!(
                                                        "EnumExtension '{}' member '{}' binds codeunit '{}' which does not implement method '{}' of interface '{}'",
                                                        ee.name, mem.name, cu_name, sig_name, iface_name
                                                    ),
                                                    line: mem.span.line as usize,
                                                    column: mem.span.column as usize,
                                                    end_line: mem.span.line as usize,
                                                    end_column: mem.span.column as usize + mem.name.len(),
                                                    hint: Some(format!(
                                                        "Add `procedure {}(...)` to codeunit '{}' to satisfy interface '{}'.",
                                                        sig_name, cu_name, iface_name
                                                    )),
                                                    ..Default::default()
                                                });
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                Item::StateMachine(sm) => {
                    let state_names: HashSet<String> =
                        sm.states.iter().map(|s| s.name.to_ascii_lowercase()).collect();
                    if !state_names.is_empty() {
                        for tr in &sm.transitions {
                            for from_st in &tr.from_states {
                                if !from_st.is_empty() && !state_names.contains(&from_st.to_ascii_lowercase()) {
                                    diags.push(CompilerDiagnosticIR {
                                        severity: DiagnosticSeverity::Error,
                                        code: diag_codes::UNKNOWN_TRANSITION_STATE.to_string(),
                                        message: format!(
                                            "Transition '{}' references undeclared source state '{}' in state machine '{}'",
                                            tr.name, from_st, sm.name
                                        ),
                                        line: tr.span.line as usize,
                                        column: tr.span.column as usize,
                                        end_line: tr.span.line as usize,
                                        end_column: tr.span.column as usize + tr.name.len() + 10,
                                        hint: Some(format!("Declare state '{}' in `states` before referencing it in transitions.", from_st)),
                                        ..Default::default()
                                    });
                                }
                            }
                            if !tr.to_state.is_empty() && !state_names.contains(&tr.to_state.to_ascii_lowercase()) {
                                diags.push(CompilerDiagnosticIR {
                                    severity: DiagnosticSeverity::Error,
                                    code: diag_codes::UNKNOWN_TRANSITION_STATE.to_string(),
                                    message: format!(
                                        "Transition '{}' references undeclared target state '{}' in state machine '{}'",
                                        tr.name, tr.to_state, sm.name
                                    ),
                                    line: tr.span.line as usize,
                                    column: tr.span.column as usize,
                                    end_line: tr.span.line as usize,
                                    end_column: tr.span.column as usize + tr.name.len() + 10,
                                    hint: Some(format!("Declare state '{}' in `states` before referencing it in transitions.", tr.to_state)),
                                    ..Default::default()
                                });
                            }
                        }
                    }
                }
                Item::Job(job) => {
                    if !is_valid_cron_expr(&job.cron) {
                        diags.push(CompilerDiagnosticIR {
                            severity: DiagnosticSeverity::Error,
                            code: diag_codes::INVALID_JOB_CRON.to_string(),
                            message: format!("Job '{}' has invalid cron expression '{}'.", job.name, job.cron),
                            line: job.span.line as usize,
                            column: job.span.column as usize,
                            end_line: job.span.line as usize,
                            end_column: job.span.column as usize + job.name.len().max(1),
                            hint: Some("Use a 5- or 6-field cron expression such as \"0 2 * * *\" or a macro like \"@daily\".".to_string()),
                            ..Default::default()
                        });
                    }
                    if let Some(cu_methods) = codeunits.get(&job.codeunit.to_ascii_lowercase()) {
                        if !cu_methods.iter().any(|m| m.eq_ignore_ascii_case(&job.procedure)) {
                            diags.push(CompilerDiagnosticIR {
                                severity: DiagnosticSeverity::Error,
                                code: diag_codes::JOB_TARGET_UNKNOWN.to_string(),
                                message: format!(
                                    "Job '{}' references missing procedure '{}' on codeunit '{}'.",
                                    job.name, job.procedure, job.codeunit
                                ),
                                line: job.span.line as usize,
                                column: job.span.column as usize,
                                end_line: job.span.line as usize,
                                end_column: job.span.column as usize + job.name.len().max(1),
                                hint: Some(format!("Declare procedure '{}' in codeunit '{}'.", job.procedure, job.codeunit)),
                                ..Default::default()
                            });
                        }
                    } else if closed_catalog || !codeunits.is_empty() {
                        diags.push(CompilerDiagnosticIR {
                            severity: if closed_catalog { DiagnosticSeverity::Error } else { DiagnosticSeverity::Warning },
                            code: diag_codes::JOB_TARGET_UNKNOWN.to_string(),
                            message: format!(
                                "Job '{}' targets codeunit '{}' which is not declared in this workspace.",
                                job.name, job.codeunit
                            ),
                            line: job.span.line as usize,
                            column: job.span.column as usize,
                            end_line: job.span.line as usize,
                            end_column: job.span.column as usize + job.name.len().max(1),
                            hint: Some(format!("Declare codeunit '{}' or check bos.json dependencies.", job.codeunit)),
                            ..Default::default()
                        });
                    }
                }
                Item::View(v) => {
                    check_view_sources(v, &table_field_sets, closed_catalog, &mut diags);
                }
                Item::Query(q) => {
                    for elem in &q.elements {
                        check_query_dataitem(&q.name, elem, &table_field_sets, closed_catalog, &mut diags);
                    }
                }
                _ => {}
            }
        }

        diags
    }
}

fn validate_annotation_diag(ann: &str, span: bosc_syntax::Span, owner: &str) -> Option<CompilerDiagnosticIR> {
    let base = ann.split(|c| c == '(' || c == ':').next().unwrap_or(ann).trim();
    if base.is_empty() {
        return None;
    }
    let known = matches!(
        base.to_ascii_lowercase().as_str(),
        "wasm"
            | "pushdown"
            | "amdp"
            | "exposed"
            | "businessevent"
            | "eventsubscriber"
            | "test"
            | "transactional"
            | "deprecated"
            | "obsolete"
            | "internal"
            | "public"
            | "api"
            | "idempotent"
            | "readonly"
            | "async"
            | "cached"
            | "retry"
            | "timeout"
            | "audit"
            | "roles"
            | "permissions"
            | "scheduled"
            | "implements"
            | "subscribe"
    );
    if known {
        None
    } else {
        Some(CompilerDiagnosticIR {
            severity: DiagnosticSeverity::Warning,
            code: diag_codes::INVALID_ANNOTATION.to_string(),
            message: format!("Unknown annotation '@{base}' on '{owner}'."),
            line: span.line.max(1) as usize,
            column: span.column.max(1) as usize,
            end_line: span.line.max(1) as usize,
            end_column: span.column.max(1) as usize + base.len() + 1,
            hint: Some("Check annotation spelling against supported BOS directives (@wasm, @pushdown, @exposed, @businessEvent, @test, ...).".to_string()),
            ..Default::default()
        })
    }
}

fn is_valid_cron_expr(cron: &str) -> bool {
    let trimmed = cron.trim();
    if trimmed.is_empty() {
        return false;
    }
    if matches!(
        trimmed.to_ascii_lowercase().as_str(),
        "@yearly" | "@annually" | "@monthly" | "@weekly" | "@daily" | "@midnight" | "@hourly"
    ) {
        return true;
    }
    let parts: Vec<&str> = trimmed.split_whitespace().collect();
    if !(5..=6).contains(&parts.len()) {
        return false;
    }
    parts.iter().all(|part| {
        !part.is_empty()
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '*' | '/' | '-' | ',' | '?' | '#'))
    })
}

fn check_table_col_ref(
    owner: &str,
    target_table: &str,
    target_col: Option<&str>,
    span: bosc_syntax::Span,
    code: &str,
    table_field_sets: &HashMap<String, HashSet<String>>,
    closed_catalog: bool,
    diags: &mut Vec<CompilerDiagnosticIR>,
) {
    if target_table.is_empty() || target_table.starts_with('_') || target_table.contains('.') {
        return;
    }
    let key = target_table.to_ascii_lowercase();
    match table_field_sets.get(&key) {
        Some(cols) => {
            if let Some(col) = target_col {
                if !col.is_empty() && col != "*" && !col.starts_with('_') && !cols.contains(&col.to_ascii_lowercase()) {
                    diags.push(CompilerDiagnosticIR {
                        severity: DiagnosticSeverity::Error,
                        code: code.to_string(),
                        message: format!("{owner} references missing column '{col}' on table '{target_table}'."),
                        line: span.line.max(1) as usize,
                        column: span.column.max(1) as usize,
                        end_line: span.line.max(1) as usize,
                        end_column: span.column.max(1) as usize + col.len().max(1),
                        hint: Some(format!("Declare field '{col}' on table '{target_table}'.")),
                        ..Default::default()
                    });
                }
            }
        }
        None if closed_catalog || !table_field_sets.is_empty() => {
            diags.push(CompilerDiagnosticIR {
                severity: if closed_catalog { DiagnosticSeverity::Error } else { DiagnosticSeverity::Warning },
                code: code.to_string(),
                message: format!("{owner} references unknown table '{target_table}'."),
                line: span.line.max(1) as usize,
                column: span.column.max(1) as usize,
                end_line: span.line.max(1) as usize,
                end_column: span.column.max(1) as usize + target_table.len().max(1),
                hint: Some(format!("Declare table '{target_table}' or add its package to bos.json dependencies.")),
                ..Default::default()
            });
        }
        None => {}
    }
}

fn check_field_cross_refs(
    table_name: &str,
    f: &FieldDef,
    table_field_sets: &HashMap<String, HashSet<String>>,
    closed_catalog: bool,
    diags: &mut Vec<CompilerDiagnosticIR>,
) {
    let owner = format!("Relation on '{}.{}'", table_name, f.name);
    if let Some(rel) = &f.relation {
        match rel {
            TableRelationAST::Simple { target_table, target_column } => {
                check_table_col_ref(
                    &owner,
                    target_table,
                    Some(target_column.as_str()),
                    f.span,
                    diag_codes::RELATION_TARGET_UNKNOWN,
                    table_field_sets,
                    closed_catalog,
                    diags,
                );
            }
            TableRelationAST::Conditional(branches) => {
                for b in branches {
                    check_table_col_ref(
                        &owner,
                        &b.target_table,
                        Some(b.target_column.as_str()),
                        b.span,
                        diag_codes::RELATION_TARGET_UNKNOWN,
                        table_field_sets,
                        closed_catalog,
                        diags,
                    );
                }
            }
        }
    }
    if let Some(ff) = &f.computed {
        let ff_owner = format!("FlowField '{}.{}'", table_name, f.name);
        check_table_col_ref(
            &ff_owner,
            &ff.target_table,
            ff.target_field.as_deref(),
            ff.span,
            diag_codes::RELATION_TARGET_UNKNOWN,
            table_field_sets,
            closed_catalog,
            diags,
        );
    }
}

fn check_view_sources(
    v: &ViewDef,
    table_field_sets: &HashMap<String, HashSet<String>>,
    closed_catalog: bool,
    diags: &mut Vec<CompilerDiagnosticIR>,
) {
    let owner = format!("View '{}'", v.name);
    check_table_col_ref(
        &owner,
        &v.source_table,
        None,
        v.span,
        diag_codes::QUERY_VIEW_TARGET_UNKNOWN,
        table_field_sets,
        closed_catalog,
        diags,
    );
    for j in &v.joins {
        check_table_col_ref(
            &owner,
            &j.target_table,
            None,
            j.span,
            diag_codes::QUERY_VIEW_TARGET_UNKNOWN,
            table_field_sets,
            closed_catalog,
            diags,
        );
    }
}

fn check_query_dataitem(
    query_name: &str,
    di: &DataItemDef,
    table_field_sets: &HashMap<String, HashSet<String>>,
    closed_catalog: bool,
    diags: &mut Vec<CompilerDiagnosticIR>,
) {
    let owner = format!("Query '{}' dataitem '{}'", query_name, di.name);
    if di.columns.is_empty() {
        check_table_col_ref(
            &owner,
            &di.table_name,
            None,
            di.span,
            diag_codes::QUERY_VIEW_TARGET_UNKNOWN,
            table_field_sets,
            closed_catalog,
            diags,
        );
    } else {
        for col in &di.columns {
            check_table_col_ref(
                &owner,
                &di.table_name,
                Some(col.source_field.as_str()),
                col.span,
                diag_codes::QUERY_VIEW_TARGET_UNKNOWN,
                table_field_sets,
                closed_catalog,
                diags,
            );
        }
    }
    for child in &di.data_items {
        check_query_dataitem(query_name, child, table_field_sets, closed_catalog, diags);
    }
}

pub(crate) fn to_snake_case(s: &str) -> String {
    bosc_ir::to_snake_case(s)
}

pub(super) fn expr_to_sql_default(expr: &Expr) -> String {
    match expr {
        Expr::StringLit(s) => format!("'{}'", sql_expr::escape_sql_str(s)),
        Expr::IntLit(n) => n.to_string(),
        Expr::DecimalLit(d) => d.clone(),
        Expr::BoolLit(b) => if *b { "TRUE".to_string() } else { "FALSE".to_string() },
        Expr::Call { callee, .. } => {
            if let Expr::Ident(name) = &**callee {
                if name == "auto" || name == "gen_random_uuid" {
                    return "gen_random_uuid()".to_string();
                } else if name == "autoNow" || name == "now" {
                    return "NOW()".to_string();
                } else if name == "autoDate" || name == "today" {
                    return "CURRENT_DATE".to_string();
                }
            }
            "NULL".to_string()
        }
        _ => "NULL".to_string(),
    }
}

pub fn format_expr(expr: &Expr) -> String {
    match expr {
        Expr::Ident(s) => s.clone(),
        Expr::StringLit(s) => s.clone(),
        Expr::IntLit(n) => n.to_string(),
        Expr::DecimalLit(d) => d.clone(),
        Expr::BoolLit(b) => b.to_string(),
        Expr::NullLit => "null".to_string(),
        Expr::Binary { left, op, right } => {
            let op_str = match op {
                BinaryOp::Eq => "==",
                BinaryOp::NotEq => "!=",
                BinaryOp::Lt => "<",
                BinaryOp::Lte => "<=",
                BinaryOp::Gt => ">",
                BinaryOp::Gte => ">=",
                BinaryOp::And => "&&",
                BinaryOp::Or => "||",
                BinaryOp::Add => "+",
                BinaryOp::Sub => "-",
                BinaryOp::Mul => "*",
                BinaryOp::Div => "/",
                BinaryOp::In => "in",
            };
            format!("{} {} {}", format_expr(left), op_str, format_expr(right))
        }
        Expr::Unary { op, operand } => {
            let op_str = match op {
                UnaryOp::Not => "!",
                UnaryOp::Neg => "-",
            };
            format!("{}{}", op_str, format_expr(operand))
        }
        Expr::MemberAccess { object, member } => format!("{}.{}", format_expr(object), member),
        Expr::Call { callee, args } => {
            let args_str: Vec<String> = args.iter().map(format_expr).collect();
            format!("{}({})", format_expr(callee), args_str.join(", "))
        }
        _ => String::new(),
    }
}

pub fn format_expr_dsl(expr: &Expr) -> String {
    match expr {
        Expr::Ident(s) => s.clone(),
        Expr::StringLit(s) => format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"")),
        Expr::IntLit(n) => n.to_string(),
        Expr::DecimalLit(d) => d.clone(),
        Expr::BoolLit(b) => b.to_string(),
        Expr::NullLit => "null".to_string(),
        Expr::Binary { left, op, right } => {
            let op_str = match op {
                BinaryOp::Eq => "==",
                BinaryOp::NotEq => "!=",
                BinaryOp::Lt => "<",
                BinaryOp::Lte => "<=",
                BinaryOp::Gt => ">",
                BinaryOp::Gte => ">=",
                BinaryOp::And => "&&",
                BinaryOp::Or => "||",
                BinaryOp::Add => "+",
                BinaryOp::Sub => "-",
                BinaryOp::Mul => "*",
                BinaryOp::Div => "/",
                BinaryOp::In => "in",
            };
            format!("{} {} {}", format_expr_dsl(left), op_str, format_expr_dsl(right))
        }
        Expr::Unary { op, operand } => {
            let op_str = match op {
                UnaryOp::Not => "!",
                UnaryOp::Neg => "-",
            };
            format!("{}{}", op_str, format_expr_dsl(operand))
        }
        Expr::MemberAccess { object, member } => format!("{}.{}", format_expr_dsl(object), member),
        Expr::Call { callee, args } => {
            let args_str: Vec<String> = args.iter().map(format_expr_dsl).collect();
            format!("{}({})", format_expr_dsl(callee), args_str.join(", "))
        }
        _ => String::new(),
    }
}

pub(super) fn sift_index_columns(filter: &Expr) -> Vec<String> {
    match filter {
        Expr::Binary { op: BinaryOp::And, left, right } => {
            let mut keys = sift_index_columns(left);
            for key in sift_index_columns(right) {
                if !keys.contains(&key) {
                    keys.push(key);
                }
            }
            keys
        }
        Expr::Binary { op: BinaryOp::Eq, left, .. } => match left.as_ref() {
            Expr::Ident(name) => vec![to_snake_case(name)],
            Expr::MemberAccess { member, .. } => vec![to_snake_case(member)],
            _ => Vec::new(),
        },
        _ => Vec::new(),
    }
}

