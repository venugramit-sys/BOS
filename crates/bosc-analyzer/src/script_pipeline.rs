//! Unified single-pass Oxc AST script pipeline for BOS-Script procedure bodies.
//!
//! Replaces the legacy multi-pass regex stripper (`ts_stripper.rs`), diagnostic parser (`ts_oxc.rs`),
//! character-level optimizer (`script_opt.rs`), and decimal rewriter (`script_rewrite.rs`) with:
//! 1. One UTF-8 byte-safe comment/string/template/regex-aware pre-pass lowering `150.50m` literals.
//! 2. One `oxc_parser::Parser` parse (emitting `BOS1001` mapped to exact `.bos` line/column).
//! 3. One Oxc AST walk producing non-overlapping byte edits, host/security diagnostics,
//!    precedence-exact scoped decimal lowering (`rec.<field>` / `xRec.<field>`),
//!    UTF-8 safe `for...of` `Model.get` -> `getMany` hoisting, and opt-in `@pushdown` IR.

use bosc_ir::{
    diag_codes, ActionIR, CompilerDiagnosticIR, DiagnosticSeverity, PushdownCmpOp, PushdownCondIR,
    PushdownStmtIR, PushdownValueIR,
};
use oxc_allocator::Allocator;
use oxc_ast::ast::*;
use oxc_parser::Parser;
use oxc_span::{GetSpan, SourceType};
use std::collections::{HashMap, HashSet};

const WRAPPER_PREFIX: &str = "async function __bos_body__() {\n";

pub struct ScriptContext<'a> {
    pub codeunit_name: Option<&'a str>,
    pub decimal_fields: &'a HashSet<String>,
    pub table_decimal_catalog: Option<&'a HashMap<String, HashSet<String>>>,
    pub is_pushdown_opted_in: bool,
    pub is_wasm_opted_in: bool,
    pub method_name: Option<&'a str>,
    pub params: &'a [(String, String)],
    pub return_type: Option<&'a str>,
    pub check_column_sql_name: Option<&'a str>,
    pub body_line: u32,
    pub body_column: u32,
}

impl<'a> ScriptContext<'a> {
    pub fn plain(decimal_fields: &'a HashSet<String>) -> Self {
        Self {
            codeunit_name: None,
            decimal_fields,
            table_decimal_catalog: None,
            is_pushdown_opted_in: false,
            is_wasm_opted_in: false,
            method_name: None,
            params: &[],
            return_type: None,
            check_column_sql_name: None,
            body_line: 1,
            body_column: 1,
        }
    }
}

pub struct CompiledScript {
    pub javascript: String,
    pub diagnostics: Vec<CompilerDiagnosticIR>,
    pub pushdown_body: Vec<PushdownStmtIR>,
    pub pushdown_eligible: bool,
    pub actions: Vec<ActionIR>,
    pub check_sql: Option<String>,
    pub wasm_bytes: Option<Vec<u8>>,
}

pub struct LoopRewrite {
    pub javascript: String,
    pub hoisted: usize,
    pub unhoisted_gets: usize,
}

#[derive(Debug, Clone)]
struct TextEdit {
    start: usize,
    end: usize,
    replacement: String,
}

#[derive(Debug, Clone, Copy)]
struct OffsetDelta {
    pre_start: usize,
    pre_end: usize,
    orig_start: usize,
    orig_end: usize,
}

pub const COLLECT_HELPER: &str = "\
function __bosCollect(rows, pick) {\n\
    const keys = [];\n\
    const seen = new Set();\n\
    for (const row of rows || []) {\n\
        const key = pick(row);\n\
        const text = String(key);\n\
        if (key !== undefined && key !== null && !seen.has(text)) { seen.add(text); keys.push(key); }\n\
    }\n\
    return keys;\n\
}\n";

pub fn ensure_collect_helper(source: &str) -> String {
    if !source.contains("__bosCollect(") || source.contains("function __bosCollect") {
        return source.to_string();
    }
    format!("{COLLECT_HELPER}{source}")
}

/// Convenience helper for contexts without a table/codeunit scope.
pub fn strip_typescript(source: &str) -> String {
    let empty = HashSet::new();
    compile_script(source, &ScriptContext::plain(&empty)).javascript
}

/// Standalone loop optimizer helper (powered by the Oxc AST pipeline).
pub fn optimize_loops(source: &str) -> LoopRewrite {
    let empty = HashSet::new();
    let compiled = compile_script(source, &ScriptContext::plain(&empty));
    let hoisted = compiled
        .diagnostics
        .iter()
        .filter(|d| d.code == diag_codes::LOOP_GET_HOISTED)
        .count();
    let unhoisted_gets = compiled
        .diagnostics
        .iter()
        .filter(|d| d.code == diag_codes::LOOP_GET_UNHOISTED)
        .count();
    LoopRewrite {
        javascript: compiled.javascript,
        hoisted,
        unhoisted_gets,
    }
}

/// Standalone codeunit `this.*` diagnostic scanner.
pub fn scan_codeunit_this(cu_name: &str, script: &str, diags: &mut Vec<CompilerDiagnosticIR>) {
    let empty = HashSet::new();
    let ctx = ScriptContext {
        codeunit_name: Some(cu_name),
        ..ScriptContext::plain(&empty)
    };
    let compiled = compile_script(script, &ctx);
    diags.extend(
        compiled
            .diagnostics
            .into_iter()
            .filter(|d| d.code == diag_codes::CODEUNIT_THIS_FORBIDDEN),
    );
}

/// Standalone `ctx.*` host member diagnostic scanner.
pub fn scan_host_members(script: &str, diags: &mut Vec<CompilerDiagnosticIR>) {
    let empty = HashSet::new();
    let compiled = compile_script(script, &ScriptContext::plain(&empty));
    diags.extend(
        compiled
            .diagnostics
            .into_iter()
            .filter(|d| d.code == diag_codes::INVALID_HOST_MEMBER),
    );
}

/// Standalone `self.Method(...)` -> `ctx.call(...)` rewriter.
pub fn rewrite_self_in_script(script: &str, cu_name: &str) -> String {
    let empty = HashSet::new();
    let ctx = ScriptContext {
        codeunit_name: Some(cu_name),
        ..ScriptContext::plain(&empty)
    };
    compile_script(script, &ctx).javascript
}

/// Standalone decimal arithmetic rewriter scoped to `rec.<field>` / `xRec.<field>`.
pub fn rewrite_decimal(source: &str, decimal_fields: &HashSet<String>) -> String {
    compile_script(source, &ScriptContext::plain(decimal_fields)).javascript
}

/// Compile one embedded BOS-Script block in a single Oxc pass.
pub fn compile_script(raw: &str, ctx: &ScriptContext<'_>) -> CompiledScript {
    if raw.trim().is_empty() {
        let mut diagnostics = Vec::new();
        if ctx.is_wasm_opted_in {
            diagnostics.push(wasm_ineligible_diag(
                ctx,
                "Method has no script body",
            ));
        }
        return CompiledScript {
            javascript: raw.to_string(),
            diagnostics,
            pushdown_body: Vec::new(),
            pushdown_eligible: false,
            actions: Vec::new(),
            check_sql: None,
            wasm_bytes: None,
        };
    }

    let (pre_source, deltas) = preprocess_decimal_literals(raw);
    let wrapped = format!("{WRAPPER_PREFIX}{pre_source}\n}}");
    let allocator = Allocator::default();
    let source_type = SourceType::script().with_typescript(true);
    let parsed = Parser::new(&allocator, &wrapped, source_type).parse();

    let mut diagnostics = Vec::new();
    if !parsed.diagnostics.is_empty() {
        for err in parsed.diagnostics.iter().take(8) {
            let offset = err
                .labels
                .first()
                .map(|l| l.offset() as usize)
                .unwrap_or(WRAPPER_PREFIX.len());
            if offset < WRAPPER_PREFIX.len() || offset > WRAPPER_PREFIX.len() + pre_source.len() {
                continue;
            }
            let pre_off = offset - WRAPPER_PREFIX.len();
            let orig_off = map_pre_to_orig(&deltas, pre_off).min(raw.len());
            let (line, column) = orig_offset_to_file_coords(raw, ctx.body_line, ctx.body_column, orig_off);
            diagnostics.push(CompilerDiagnosticIR {
                severity: DiagnosticSeverity::Error,
                code: diag_codes::TS_SYNTAX.to_string(),
                message: format!("TypeScript syntax: {err}"),
                line,
                column,
                end_line: line,
                end_column: column + 1,
                hint: Some(
                    "Procedure bodies are TypeScript. Fix the syntax before Apply; types are erased after this check."
                        .to_string(),
                ),
                ..Default::default()
            });
        }
    }

    let mut state = WalkState {
        raw,
        pre_source: &pre_source,
        deltas: &deltas,
        ctx,
        edits: Vec::new(),
        diagnostics,
        loop_counter: 0,
        local_scopes: vec![HashMap::new()],
    };

    let mut pushdown_body = Vec::new();
    let mut pushdown_eligible = false;
    let mut actions = Vec::new();
    let mut check_sql = None;
    let mut wasm_bytes = None;

    if let Some(Statement::FunctionDeclaration(wrapper_fn)) = parsed.program.body.first() {
        if let Some(body) = &wrapper_fn.body {
            actions = extract_actions_from_oxc(&body.statements, &pre_source);
            if let Some(col_sql) = ctx.check_column_sql_name {
                if parsed.diagnostics.is_empty() {
                    check_sql = extract_check_sql_from_oxc(&body.statements, col_sql);
                }
            }
            for stmt in &body.statements {
                state.visit_statement(stmt);
            }
            if ctx.is_wasm_opted_in && parsed.diagnostics.is_empty() {
                let m_name = ctx.method_name.unwrap_or("run");
                match crate::wasm_transpiler::transpile_oxc_function_to_wat(
                    m_name,
                    ctx.params,
                    ctx.return_type,
                    &body.statements,
                ) {
                    Ok(wat) => wasm_bytes = Some(wat.into_bytes()),
                    Err(reason) => {
                        state.diagnostics.push(wasm_ineligible_diag(ctx, &reason));
                    }
                }
            }
            if ctx.is_pushdown_opted_in {
                if parsed.diagnostics.is_empty() {
                    match lower_pushdown_stmts(&body.statements, &pre_source, raw, &deltas, ctx) {
                        Ok(stmts) if !stmts.is_empty() => {
                            pushdown_body = stmts;
                            pushdown_eligible = true;
                        }
                        Ok(_) => {
                            state.diagnostics.push(CompilerDiagnosticIR {
                                severity: DiagnosticSeverity::Error,
                                code: diag_codes::PUSHDOWN_INELIGIBLE.to_string(),
                                message: "Pushdown method has no translatable statements.".to_string(),
                                line: ctx.body_line as usize,
                                column: ctx.body_column as usize,
                                end_line: ctx.body_line as usize,
                                end_column: ctx.body_column as usize + 1,
                                hint: Some(
                                    "Remove @pushdown, or include assignments, assertions, testField, or ctx.audit.log."
                                        .to_string(),
                                ),
                                ..Default::default()
                            });
                        }
                        Err(diag) => {
                            state.diagnostics.push(diag);
                        }
                    }
                }
            }
        }
    }

    scan_forbidden_ddl(raw, ctx.body_line, ctx.body_column, &mut state.diagnostics);

    let edited = apply_edits(&pre_source, state.edits);
    let javascript = ensure_collect_helper(&edited);

    CompiledScript {
        javascript,
        diagnostics: state.diagnostics,
        pushdown_body,
        pushdown_eligible,
        actions,
        check_sql,
        wasm_bytes,
    }
}

fn to_pre_span(span: oxc_span::Span, pre_len: usize) -> Option<(usize, usize)> {
    let base = WRAPPER_PREFIX.len();
    let s = span.start as usize;
    let e = span.end as usize;
    if s < base || e < s || e > base + pre_len {
        return None;
    }
    Some((s - base, e - base))
}

fn blank_preserving_newlines(slice: &str) -> String {
    let mut out = String::with_capacity(slice.len());
    for ch in slice.chars() {
        if ch == '\n' || ch == '\r' {
            out.push(ch);
        } else {
            out.push(' ');
        }
    }
    out
}

fn pad_newlines_to_match(rendered: &str, original: &str) -> String {
    let orig_nl = original.bytes().filter(|&b| b == b'\n').count();
    let cur_nl = rendered.bytes().filter(|&b| b == b'\n').count();
    if orig_nl > cur_nl {
        let mut out = String::with_capacity(rendered.len() + (orig_nl - cur_nl));
        out.push_str(rendered);
        for _ in 0..(orig_nl - cur_nl) {
            out.push('\n');
        }
        out
    } else {
        rendered.to_string()
    }
}

fn apply_edits(source: &str, mut edits: Vec<TextEdit>) -> String {
    if edits.is_empty() {
        return source.to_string();
    }
    edits.sort_by(|a, b| a.start.cmp(&b.start).then_with(|| a.end.cmp(&b.end)));

    let mut out = String::with_capacity(source.len() + 64);
    let mut cursor = 0usize;
    for edit in edits {
        if edit.start < cursor || edit.end > source.len() || edit.start > edit.end {
            continue;
        }
        out.push_str(&source[cursor..edit.start]);
        out.push_str(&edit.replacement);
        cursor = edit.end;
    }
    out.push_str(&source[cursor..]);
    out
}

struct WalkState<'a> {
    raw: &'a str,
    pre_source: &'a str,
    deltas: &'a [OffsetDelta],
    ctx: &'a ScriptContext<'a>,
    edits: Vec<TextEdit>,
    diagnostics: Vec<CompilerDiagnosticIR>,
    loop_counter: usize,
    local_scopes: Vec<HashMap<String, HashSet<String>>>,
}

impl<'a> WalkState<'a> {
    fn push_scope(&mut self) {
        self.local_scopes.push(HashMap::new());
    }

    fn pop_scope(&mut self) {
        if self.local_scopes.len() > 1 {
            self.local_scopes.pop();
        }
    }

    fn bind_local(&mut self, name: &str, fields: HashSet<String>) {
        if let Some(top) = self.local_scopes.last_mut() {
            top.insert(name.to_string(), fields);
        }
    }

    fn lookup_local_decimals(&self, name: &str) -> Option<&HashSet<String>> {
        self.local_scopes.iter().rev().find_map(|s| s.get(name))
    }

    fn resolve_table_decimals(&self, table_name: &str) -> Option<HashSet<String>> {
        self.ctx
            .table_decimal_catalog?
            .get(&table_name.to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .cloned()
    }

    fn infer_table_from_expr<'b>(&self, mut expr: &'b Expression<'b>, is_many: bool) -> Option<String> {
        loop {
            expr = unwrap_ts(expr);
            match expr {
                Expression::AwaitExpression(ae) => expr = &ae.argument,
                Expression::LogicalExpression(le)
                    if is_many && matches!(le.operator, LogicalOperator::Or | LogicalOperator::Coalesce) =>
                {
                    expr = &le.left;
                }
                _ => break,
            }
        }
        match expr {
            Expression::CallExpression(call) => {
                if let Expression::StaticMemberExpression(m) = unwrap_ts(&call.callee) {
                    let method = m.property.name.as_str();
                    let ok = if is_many {
                        matches!(method, "findMany" | "getMany" | "all" | "list")
                    } else {
                        matches!(method, "get" | "findOne" | "first" | "findFirst" | "create" | "insert" | "modify")
                    };
                    if ok {
                        match unwrap_ts(&m.object) {
                            Expression::Identifier(id) => return Some(id.name.as_str().to_string()),
                            Expression::StaticMemberExpression(outer) => {
                                if let Expression::Identifier(ns) = unwrap_ts(&outer.object) {
                                    if ns.name == "models" {
                                        return Some(outer.property.name.as_str().to_string());
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
                None
            }
            Expression::Identifier(id) if is_many => Some(id.name.as_str().to_string()),
            _ => None,
        }
    }

    fn pre_span(&self, span: oxc_span::Span) -> Option<(usize, usize)> {
        to_pre_span(span, self.pre_source.len())
    }

    fn emit_diag(
        &mut self,
        severity: DiagnosticSeverity,
        code: &str,
        message: String,
        span: oxc_span::Span,
        hint: Option<String>,
    ) {
        let (pre_s, pre_e) = self.pre_span(span).unwrap_or((0, 0));
        let orig_s = map_pre_to_orig(self.deltas, pre_s).min(self.raw.len());
        let orig_e = map_pre_to_orig(self.deltas, pre_e).min(self.raw.len());
        let (line, column) =
            orig_offset_to_file_coords(self.raw, self.ctx.body_line, self.ctx.body_column, orig_s);
        let (end_line, end_column) =
            orig_offset_to_file_coords(self.raw, self.ctx.body_line, self.ctx.body_column, orig_e);
        self.diagnostics.push(CompilerDiagnosticIR {
            severity,
            code: code.to_string(),
            message,
            line,
            column,
            end_line,
            end_column: end_column.max(column + 1),
            hint,
            ..Default::default()
        });
    }

    fn blank_span(&mut self, span: oxc_span::Span) {
        if let Some((s, e)) = self.pre_span(span) {
            let slice = &self.pre_source[s..e];
            self.edits.push(TextEdit {
                start: s,
                end: e,
                replacement: blank_preserving_newlines(slice),
            });
        }
    }

    fn blank_range(&mut self, start: usize, end: usize) {
        if start <= end && end <= self.pre_source.len() {
            let slice = &self.pre_source[start..end];
            self.edits.push(TextEdit {
                start,
                end,
                replacement: blank_preserving_newlines(slice),
            });
        }
    }

    fn visit_statement(&mut self, stmt: &Statement<'_>) {
        match stmt {
            Statement::TSInterfaceDeclaration(d) => {
                self.blank_span(d.span);
            }
            Statement::TSTypeAliasDeclaration(d) => {
                self.blank_span(d.span);
            }
            Statement::TSNamespaceDeclaration(d) => {
                self.blank_span(d.span);
            }
            Statement::TSExternalModuleDeclaration(d) => {
                self.blank_span(d.span);
            }
            Statement::TSGlobalDeclaration(d) => {
                self.blank_span(d.span);
            }
            Statement::ImportDeclaration(d) => {
                if d.import_kind.is_type() {
                    self.blank_span(d.span);
                }
            }
            Statement::TSEnumDeclaration(d) => {
                if let Some((s, e)) = self.pre_span(d.span) {
                    let orig = &self.pre_source[s..e];
                    let mut members = Vec::with_capacity(d.body.members.len());
                    for m in &d.body.members {
                        let name = match &m.id {
                            TSEnumMemberName::Identifier(id) => id.name.as_str().to_string(),
                            TSEnumMemberName::String(st) => st.value.as_str().to_string(),
                            TSEnumMemberName::ComputedString(st) => st.value.as_str().to_string(),
                            TSEnumMemberName::ComputedTemplateString(_) => continue,
                        };
                        let val_expr = match &m.initializer {
                            Some(Expression::NumericLiteral(n)) => n.raw.as_ref().map(|r| r.as_str().to_string()).unwrap_or_else(|| n.value.to_string()),
                            Some(Expression::StringLiteral(st)) => serde_json::to_string(st.value.as_str()).unwrap_or_else(|_| format!("\"{name}\"")),
                            _ => serde_json::to_string(&name).unwrap_or_else(|_| format!("\"{name}\"")),
                        };
                        members.push(format!("{name}: {val_expr}"));
                    }
                    let rendered = format!(
                        "const {} = Object.freeze({{ {} }});",
                        d.id.name,
                        members.join(", ")
                    );
                    self.edits.push(TextEdit {
                        start: s,
                        end: e,
                        replacement: pad_newlines_to_match(&rendered, orig),
                    });
                }
            }
            Statement::BlockStatement(b) => {
                self.push_scope();
                for s in &b.body {
                    self.visit_statement(s);
                }
                self.pop_scope();
            }
            Statement::VariableDeclaration(vd) => {
                if matches!(vd.kind, VariableDeclarationKind::Using | VariableDeclarationKind::AwaitUsing) {
                    if let Some((s, _)) = self.pre_span(vd.span) {
                        let kw = if vd.kind == VariableDeclarationKind::AwaitUsing {
                            "await using"
                        } else {
                            "using"
                        };
                        if self.pre_source[s..].starts_with(kw) {
                            self.edits.push(TextEdit {
                                start: s,
                                end: s + kw.len(),
                                replacement: "const".to_string(),
                            });
                        }
                    }
                }
                for decl in &vd.declarations {
                    if let Some(ty) = &decl.type_annotation {
                        self.blank_span(ty.span);
                    }
                    if let Some(init) = &decl.init {
                        self.visit_expression(init);
                        if let BindingPattern::BindingIdentifier(id) = &decl.id {
                            if let Some(tbl) = self.infer_table_from_expr(init, false) {
                                if let Some(decs) = self.resolve_table_decimals(&tbl) {
                                    self.bind_local(id.name.as_str(), decs);
                                }
                            }
                        }
                    }
                }
            }
            Statement::ExpressionStatement(es) => {
                self.visit_expression(&es.expression);
            }
            Statement::ReturnStatement(rs) => {
                if let Some(arg) = &rs.argument {
                    self.visit_expression(arg);
                }
            }
            Statement::ThrowStatement(ts) => {
                self.visit_expression(&ts.argument);
            }
            Statement::IfStatement(is) => {
                self.visit_expression(&is.test);
                self.visit_statement(&is.consequent);
                if let Some(alt) = &is.alternate {
                    self.visit_statement(alt);
                }
            }
            Statement::WhileStatement(ws) => {
                self.visit_expression(&ws.test);
                self.visit_statement(&ws.body);
            }
            Statement::DoWhileStatement(dws) => {
                self.visit_statement(&dws.body);
                self.visit_expression(&dws.test);
            }
            Statement::ForStatement(fs) => {
                if let Some(init) = &fs.init {
                    match init {
                        ForStatementInit::VariableDeclaration(vd) => {
                            for decl in &vd.declarations {
                                if let Some(ty) = &decl.type_annotation {
                                    self.blank_span(ty.span);
                                }
                                if let Some(expr) = &decl.init {
                                    self.visit_expression(expr);
                                }
                            }
                        }
                        _ => {
                            if let Some(expr) = init.as_expression() {
                                self.visit_expression(expr);
                            }
                        }
                    }
                }
                if let Some(test) = &fs.test {
                    self.visit_expression(test);
                }
                if let Some(update) = &fs.update {
                    self.visit_expression(update);
                }
                self.visit_statement(&fs.body);
            }
            Statement::ForInStatement(fis) => {
                if let ForStatementLeft::VariableDeclaration(vd) = &fis.left {
                    for decl in &vd.declarations {
                        if let Some(ty) = &decl.type_annotation {
                            self.blank_span(ty.span);
                        }
                    }
                }
                self.visit_expression(&fis.right);
                self.visit_statement(&fis.body);
            }
            Statement::ForOfStatement(fos) => {
                let mut var_name = None;
                if let ForStatementLeft::VariableDeclaration(vd) = &fos.left {
                    for decl in &vd.declarations {
                        if let Some(ty) = &decl.type_annotation {
                            self.blank_span(ty.span);
                        }
                    }
                    if let Some(first) = vd.declarations.first() {
                        if let BindingPattern::BindingIdentifier(id) = &first.id {
                            var_name = Some(id.name.as_str().to_string());
                        }
                    }
                }
                self.visit_expression(&fos.right);

                let mut hoisted_here = 0usize;
                let mut unhoisted_here = 0usize;
                let mut handled_call_spans = HashSet::new();

                if let Some(ref loop_var) = var_name {
                    if let Some((for_start, _)) = self.pre_span(fos.span) {
                        if let Some((rhs_s, rhs_e)) = self.pre_span(fos.right.span()) {
                            let iterable_src = &self.pre_source[rhs_s..rhs_e];
                            let mut gets = Vec::new();
                            collect_hoistable_gets_in_stmt(&fos.body, loop_var, &mut gets, &mut unhoisted_here);
                            if !gets.is_empty() {
                                let base_idx = self.loop_counter;
                                self.loop_counter += 1;
                                let mut preamble = String::new();
                                let mut maps: Vec<(String, String, String)> = Vec::new();
                                for g in gets {
                                    let map_name = if let Some(existing) = maps
                                        .iter()
                                        .find(|(_, m, f)| m == &g.model && f == &g.field)
                                    {
                                        existing.0.clone()
                                    } else {
                                        let m_name = format!("__bosMap{}_{}", base_idx, maps.len());
                                        preamble.push_str(&format!(
                                            "const {m_name} = new Map(({model}.getMany(__bosCollect({iterable_src}, (row) => row.{field})) || []).map((r) => [String(r.__bosKey), r]));\n",
                                            model = g.model,
                                            field = g.field,
                                        ));
                                        maps.push((m_name.clone(), g.model, g.field.clone()));
                                        hoisted_here += 1;
                                        m_name
                                    };
                                    if let Some((cs, ce)) = self.pre_span(g.call_span) {
                                        handled_call_spans.insert(g.call_span.start);
                                        self.edits.push(TextEdit {
                                            start: cs,
                                            end: ce,
                                            replacement: format!(
                                                "{map_name}.get(String({loop_var}.{field})) ?? null",
                                                field = g.field
                                            ),
                                        });
                                    }
                                }
                                if !preamble.is_empty() {
                                    self.edits.push(TextEdit {
                                        start: for_start,
                                        end: for_start,
                                        replacement: preamble,
                                    });
                                }
                            }
                        }
                    }
                } else {
                    unhoisted_here += count_direct_gets_in_stmt(&fos.body);
                }

                if hoisted_here > 0 {
                    self.emit_diag(
                        DiagnosticSeverity::Info,
                        diag_codes::LOOP_GET_HOISTED,
                        format!(
                            "Hoisted {} Model.get call(s) out of a for...of loop into getMany (one query for the keys).",
                            hoisted_here
                        ),
                        fos.span,
                        Some("The stored script reads the keys once, then looks each row up in a Map.".to_string()),
                    );
                } else if unhoisted_here > 0 {
                    self.emit_diag(
                        DiagnosticSeverity::Warning,
                        diag_codes::LOOP_GET_UNHOISTED,
                        "A database get() sits inside a loop and was not rewritten. Use getMany(keys) or modifyAll / deleteAll.".to_string(),
                        fos.span,
                        Some("for (const row of rows) { Model.get(row.key) } is rewritten. Other loop shapes are left as written.".to_string()),
                    );
                }

                self.push_scope();
                if let Some(ref loop_var) = var_name {
                    if let Some(tbl) = self.infer_table_from_expr(&fos.right, true) {
                        if let Some(decs) = self.resolve_table_decimals(&tbl) {
                            self.bind_local(loop_var, decs);
                        }
                    }
                }
                self.visit_statement_skipping(&fos.body, &handled_call_spans);
                self.pop_scope();
            }
            Statement::SwitchStatement(ss) => {
                self.visit_expression(&ss.discriminant);
                for case in &ss.cases {
                    if let Some(test) = &case.test {
                        self.visit_expression(test);
                    }
                    for s in &case.consequent {
                        self.visit_statement(s);
                    }
                }
            }
            Statement::TryStatement(ts) => {
                for s in &ts.block.body {
                    self.visit_statement(s);
                }
                if let Some(handler) = &ts.handler {
                    if let Some(param) = &handler.param {
                        if let Some(ty) = &param.type_annotation {
                            self.blank_span(ty.span);
                        }
                    }
                    for s in &handler.body.body {
                        self.visit_statement(s);
                    }
                }
                if let Some(fin) = &ts.finalizer {
                    for s in &fin.body {
                        self.visit_statement(s);
                    }
                }
            }
            Statement::FunctionDeclaration(fd) => {
                self.visit_function(fd);
            }
            Statement::ClassDeclaration(cd) => {
                self.visit_class(cd);
            }
            _ => {}
        }
    }

    fn visit_statement_skipping(&mut self, stmt: &Statement<'_>, skip_call_starts: &HashSet<u32>) {
        if skip_call_starts.is_empty() {
            self.visit_statement(stmt);
            return;
        }
        match stmt {
            Statement::BlockStatement(b) => {
                for s in &b.body {
                    self.visit_statement_skipping(s, skip_call_starts);
                }
            }
            Statement::VariableDeclaration(vd) => {
                for decl in &vd.declarations {
                    if let Some(ty) = &decl.type_annotation {
                        self.blank_span(ty.span);
                    }
                    if let Some(init) = &decl.init {
                        self.visit_expression_skipping(init, skip_call_starts);
                    }
                }
            }
            Statement::ExpressionStatement(es) => {
                self.visit_expression_skipping(&es.expression, skip_call_starts);
            }
            Statement::IfStatement(is) => {
                self.visit_expression_skipping(&is.test, skip_call_starts);
                self.visit_statement_skipping(&is.consequent, skip_call_starts);
                if let Some(alt) = &is.alternate {
                    self.visit_statement_skipping(alt, skip_call_starts);
                }
            }
            _ => self.visit_statement(stmt),
        }
    }

    fn visit_expression_skipping(&mut self, expr: &Expression<'_>, skip_call_starts: &HashSet<u32>) {
        if let Expression::CallExpression(call) = expr {
            if skip_call_starts.contains(&call.span.start) {
                return;
            }
        }
        self.visit_expression(expr);
    }

    fn visit_function(&mut self, f: &Function<'_>) {
        if let Some(tp) = &f.type_parameters {
            self.blank_span(tp.span);
        }
        if let Some(this_param) = &f.this_param {
            self.blank_span(this_param.span);
        }
        for p in &f.params.items {
            if p.accessibility.is_some() || p.readonly || p.r#override {
                if let (Some((ps, _)), Some((pat_s, _))) =
                    (self.pre_span(p.span), self.pre_span(p.pattern.span()))
                {
                    if ps < pat_s {
                        self.blank_range(ps, pat_s);
                    }
                }
            }
            if let Some(ty) = &p.type_annotation {
                self.blank_span(ty.span);
            }
            if let Some(init) = &p.initializer {
                self.visit_expression(init);
            }
        }
        if let Some(rest) = &f.params.rest {
            if let Some(ty) = &rest.type_annotation {
                self.blank_span(ty.span);
            }
        }
        if let Some(rt) = &f.return_type {
            self.blank_span(rt.span);
        }
        if let Some(body) = &f.body {
            self.push_scope();
            for s in &body.statements {
                self.visit_statement(s);
            }
            self.pop_scope();
        }
    }

    fn visit_class(&mut self, c: &Class<'_>) {
        for dec in &c.decorators {
            self.blank_span(dec.span);
        }
        if let Some(tp) = &c.type_parameters {
            self.blank_span(tp.span);
        }
        if let Some(stp) = c.heritage.as_ref().and_then(|h| h.type_arguments.as_ref()) {
            self.blank_span(stp.span);
        }
        if let Some(h) = &c.heritage {
            self.visit_expression(&h.expression);
        }
        for imp in &c.implements {
            self.blank_span(imp.span);
        }
        for elem in &c.body.body {
            match elem {
                ClassElement::MethodDefinition(m) => {
                    for dec in &m.decorators {
                        self.blank_span(dec.span);
                    }
                    self.visit_function(&m.value);
                }
                ClassElement::PropertyDefinition(p) => {
                    for dec in &p.decorators {
                        self.blank_span(dec.span);
                    }
                    if let Some(ty) = &p.type_annotation {
                        self.blank_span(ty.span);
                    }
                    if let Some(val) = &p.value {
                        self.visit_expression(val);
                    }
                }
                ClassElement::StaticBlock(sb) => {
                    for s in &sb.body {
                        self.visit_statement(s);
                    }
                }
                _ => {}
            }
        }
    }

    fn visit_expression(&mut self, expr: &Expression<'_>) {
        match expr {
            Expression::ThisExpression(te) => {
                if let Some(cu_name) = self.ctx.codeunit_name {
                    self.emit_diag(
                        DiagnosticSeverity::Error,
                        diag_codes::CODEUNIT_THIS_FORBIDDEN,
                        format!("'this' is not valid inside codeunit '{cu_name}'"),
                        te.span,
                        Some(format!(
                            "'this' is not bound inside QuickJS codeunits. Use 'self.method(...)' or 'ctx.call(\"{cu_name}\", \"method\", params)'."
                        )),
                    );
                }
            }
            Expression::TSAsExpression(e) => {
                self.visit_expression(&e.expression);
                if let (Some((_, inner_end)), Some((_, outer_end))) =
                    (self.pre_span(e.expression.span()), self.pre_span(e.span))
                {
                    self.blank_range(inner_end, outer_end);
                }
            }
            Expression::TSSatisfiesExpression(e) => {
                self.visit_expression(&e.expression);
                if let (Some((_, inner_end)), Some((_, outer_end))) =
                    (self.pre_span(e.expression.span()), self.pre_span(e.span))
                {
                    self.blank_range(inner_end, outer_end);
                }
            }
            Expression::TSNonNullExpression(e) => {
                self.visit_expression(&e.expression);
                if let (Some((_, inner_end)), Some((_, outer_end))) =
                    (self.pre_span(e.expression.span()), self.pre_span(e.span))
                {
                    self.blank_range(inner_end, outer_end);
                }
            }
            Expression::TSTypeAssertion(e) => {
                if let (Some((outer_start, _)), Some((inner_start, _))) =
                    (self.pre_span(e.span), self.pre_span(e.expression.span()))
                {
                    self.blank_range(outer_start, inner_start);
                }
                self.visit_expression(&e.expression);
            }
            Expression::TSInstantiationExpression(e) => {
                self.visit_expression(&e.expression);
                self.blank_span(e.type_arguments.span);
            }
            Expression::ParenthesizedExpression(e) => {
                self.visit_expression(&e.expression);
            }
            Expression::UnaryExpression(e) => {
                if e.operator == UnaryOperator::UnaryNegation && self.is_decimal_expr(&e.argument) {
                    if let Some((s, end)) = self.pre_span(e.span) {
                        // Decimal rewrite returns early; still reject bad ctx.decimal("...") args.
                        self.emit_invalid_decimal_literal_diags(&e.argument);
                        let mut mixed = false;
                        let rendered = self.render_decimal_expr(expr, true, &mut mixed);
                        if mixed {
                            self.emit_diag(
                                DiagnosticSeverity::Warning,
                                diag_codes::DECIMAL_MIXED_MATH,
                                "Arithmetic mixes a Decimal table column with an untyped expression. Prefer explicit ctx.decimal(...)."
                                    .to_string(),
                                e.span,
                                Some("Wrap non-record quantities with ctx.decimal(val) to guarantee exact 128-bit math.".to_string()),
                            );
                        }
                        self.edits.push(TextEdit {
                            start: s,
                            end,
                            replacement: rendered,
                        });
                        return;
                    }
                }
                self.visit_expression(&e.argument);
            }
            Expression::UpdateExpression(e) => {
                if let SimpleAssignmentTarget::StaticMemberExpression(m) = &e.argument {
                    self.check_member_expr(m);
                }
            }
            Expression::LogicalExpression(e) => {
                self.visit_expression(&e.left);
                self.visit_expression(&e.right);
            }
            Expression::ConditionalExpression(e) => {
                self.visit_expression(&e.test);
                self.visit_expression(&e.consequent);
                self.visit_expression(&e.alternate);
            }
            Expression::AssignmentExpression(e) => {
                if let Some(op_method) = match e.operator {
                    AssignmentOperator::Addition => Some("add"),
                    AssignmentOperator::Subtraction => Some("sub"),
                    AssignmentOperator::Multiplication => Some("mul"),
                    AssignmentOperator::Division => Some("div"),
                    _ => None,
                } {
                    if self.assignment_target_is_decimal_field(&e.left) {
                        if let (Some((s, end)), Some((ls, le))) =
                            (self.pre_span(e.span), self.pre_span(e.left.span()))
                        {
                            self.visit_assignment_target(&e.left);
                            let lhs_src = self.pre_source[ls..le].trim();
                            let mut mixed = !self.is_strict_decimal_operand(&e.right);
                            let rhs_rendered = self.render_decimal_expr(&e.right, false, &mut mixed);
                            if mixed {
                                self.emit_diag(
                                    DiagnosticSeverity::Warning,
                                    diag_codes::DECIMAL_MIXED_MATH,
                                    "Arithmetic mixes a Decimal table column with an untyped expression. Prefer explicit ctx.decimal(...)."
                                        .to_string(),
                                    e.span,
                                    Some("Wrap non-record quantities with ctx.decimal(val) to guarantee exact 128-bit math.".to_string()),
                                );
                            }
                            self.edits.push(TextEdit {
                                start: s,
                                end,
                                replacement: format!("{lhs_src} = ctx.decimal({lhs_src}).{op_method}({rhs_rendered}).toString()"),
                            });
                            return;
                        }
                    }
                }
                self.visit_assignment_target(&e.left);
                self.visit_expression(&e.right);
            }
            Expression::BinaryExpression(bin) => {
                if self.is_decimal_binary(bin) {
                    if let Some((s, e)) = self.pre_span(bin.span) {
                        // Decimal rewrite returns early; still reject bad ctx.decimal("...") args.
                        self.emit_invalid_decimal_literal_diags(&bin.left);
                        self.emit_invalid_decimal_literal_diags(&bin.right);
                        let mut mixed = false;
                        let rendered = self.render_decimal_expr(expr, true, &mut mixed);
                        if mixed {
                            self.emit_diag(
                                DiagnosticSeverity::Warning,
                                diag_codes::DECIMAL_MIXED_MATH,
                                "Arithmetic mixes a Decimal table column with an untyped expression. Prefer explicit ctx.decimal(...)."
                                    .to_string(),
                                bin.span,
                                Some("Wrap non-record quantities with ctx.decimal(val) to guarantee exact 128-bit math.".to_string()),
                            );
                        }
                        self.edits.push(TextEdit {
                            start: s,
                            end: e,
                            replacement: rendered,
                        });
                        return;
                    }
                }
                self.visit_expression(&bin.left);
                self.visit_expression(&bin.right);
            }
            Expression::CallExpression(call) => {
                if let Expression::Identifier(id) = &call.callee {
                    if id.name == "eval" {
                        self.emit_diag(
                            DiagnosticSeverity::Error,
                            diag_codes::EVAL_FORBIDDEN,
                            "Dynamic code execution via `eval(...)` is forbidden in BOS-Script sandbox for security."
                                .to_string(),
                            call.span,
                            Some("Use strongly typed `models.<Table>` repository methods or `ctx` APIs instead."
                                .to_string()),
                        );
                    }
                }
                if is_ctx_decimal_call(call)
                    && let Some(arg) = call.arguments.first().and_then(|a| a.as_expression())
                    && let Expression::StringLiteral(s) = unwrap_ts(arg)
                    && !is_decimal_literal_text(s.value.as_str())
                {
                    self.emit_diag(
                        DiagnosticSeverity::Error,
                        diag_codes::DECIMAL_LITERAL_INVALID,
                        format!("ctx.decimal(\"{}\") is not a decimal number", s.value.as_str()),
                        s.span,
                        Some("Write digits with an optional sign and fraction, e.g. ctx.decimal(\"-150.50\").".to_string()),
                    );
                }
                if let Some(tp) = &call.type_arguments {
                    self.blank_span(tp.span);
                }
                if let Some(cu_name) = self.ctx.codeunit_name {
                    if let Expression::StaticMemberExpression(m) = &call.callee {
                        if let Expression::Identifier(obj) = &m.object {
                            if obj.name == "self" {
                                if let (Some((call_s, _)), Some((_, callee_e))) =
                                    (self.pre_span(call.span), self.pre_span(m.span))
                                {
                                    // Find '(' after callee
                                    if let Some(paren_rel) = self.pre_source[callee_e..].find('(') {
                                        let open_paren = callee_e + paren_rel;
                                        let replacement = if call.arguments.is_empty() {
                                            format!("ctx.call(\"{cu_name}\", \"{}\"", m.property.name)
                                        } else {
                                            format!("ctx.call(\"{cu_name}\", \"{}\", ", m.property.name)
                                        };
                                        self.edits.push(TextEdit {
                                            start: call_s,
                                            end: open_paren + 1,
                                            replacement,
                                        });
                                        for arg in &call.arguments {
                                            self.visit_argument(arg);
                                        }
                                        return;
                                    }
                                }
                            }
                        }
                    }
                }
                self.visit_expression(&call.callee);
                for arg in &call.arguments {
                    self.visit_argument(arg);
                }
            }
            Expression::NewExpression(ne) => {
                if let Expression::Identifier(id) = &ne.callee {
                    if id.name == "Function" {
                        self.emit_diag(
                            DiagnosticSeverity::Error,
                            diag_codes::EVAL_FORBIDDEN,
                            "Dynamic code construction via `new Function(...)` is forbidden in BOS-Script sandbox for security."
                                .to_string(),
                            ne.span,
                            Some("Use strongly typed `models.<Table>` repository methods or `ctx` APIs instead."
                                .to_string()),
                        );
                    }
                }
                if let Some(tp) = &ne.type_arguments {
                    self.blank_span(tp.span);
                }
                self.visit_expression(&ne.callee);
                for arg in &ne.arguments {
                    self.visit_argument(arg);
                }
            }
            Expression::StaticMemberExpression(m) => {
                if self.check_member_expr(m) {
                    return;
                }
                self.visit_expression(&m.object);
            }
            Expression::ComputedMemberExpression(m) => {
                self.visit_expression(&m.object);
                self.visit_expression(&m.expression);
            }
            Expression::ArrowFunctionExpression(af) => {
                if let Some(tp) = &af.type_parameters {
                    self.blank_span(tp.span);
                }
                for p in &af.params.items {
                    if let Some(ty) = &p.type_annotation {
                        self.blank_span(ty.span);
                    }
                    if let Some(init) = &p.initializer {
                        self.visit_expression(init);
                    }
                }
                if let Some(rest) = &af.params.rest {
                    if let Some(ty) = &rest.type_annotation {
                        self.blank_span(ty.span);
                    }
                }
                if let Some(rt) = &af.return_type {
                    self.blank_span(rt.span);
                }
                match &af.body {
                    ArrowFunctionBody::FunctionBody(fb) => {
                        self.push_scope();
                        for s in &fb.statements {
                            self.visit_statement(s);
                        }
                        self.pop_scope();
                    }
                    _ => {
                        if let Some(e) = af.body.as_expression() {
                            self.visit_expression(e);
                        }
                    }
                }
            }
            Expression::FunctionExpression(f) => {
                self.visit_function(f);
            }
            Expression::ArrayExpression(arr) => {
                for el in &arr.elements {
                    match el {
                        ArrayExpressionElement::SpreadElement(se) => self.visit_expression(&se.argument),
                        ArrayExpressionElement::Elision(_) => {}
                        _ => {
                            if let Some(e) = el.as_expression() {
                                self.visit_expression(e);
                            }
                        }
                    }
                }
            }
            Expression::ObjectExpression(obj) => {
                for prop in &obj.properties {
                    match prop {
                        ObjectPropertyKind::ObjectProperty(p) => self.visit_expression(&p.value),
                        ObjectPropertyKind::SpreadProperty(sp) => self.visit_expression(&sp.argument),
                    }
                }
            }
            Expression::TemplateLiteral(tl) => {
                for e in &tl.expressions {
                    self.visit_expression(e);
                }
            }
            Expression::AwaitExpression(ae) => {
                self.visit_expression(&ae.argument);
            }
            Expression::SequenceExpression(se) => {
                for e in &se.expressions {
                    self.visit_expression(e);
                }
            }
            Expression::ChainExpression(ce) => match &ce.expression {
                ChainElement::CallExpression(call) => {
                    if let Some(tp) = &call.type_arguments {
                        self.blank_span(tp.span);
                    }
                    self.visit_expression(&call.callee);
                    for arg in &call.arguments {
                        self.visit_argument(arg);
                    }
                }
                ChainElement::StaticMemberExpression(m) => {
                    if !self.check_member_expr(m) {
                        self.visit_expression(&m.object);
                    }
                }
                ChainElement::ComputedMemberExpression(m) => {
                    self.visit_expression(&m.object);
                    self.visit_expression(&m.expression);
                }
                ChainElement::TSNonNullExpression(e) => {
                    self.visit_expression(&e.expression);
                }
                _ => {}
            },
            _ => {}
        }
    }

    fn visit_argument(&mut self, arg: &Argument<'_>) {
        match arg {
            Argument::SpreadElement(se) => self.visit_expression(&se.argument),
            _ => {
                if let Some(e) = arg.as_expression() {
                    self.visit_expression(e);
                }
            }
        }
    }

    fn visit_assignment_target(&mut self, target: &AssignmentTarget<'_>) {
        match target {
            AssignmentTarget::StaticMemberExpression(m) => {
                if let Expression::ThisExpression(te) = &m.object {
                    if let Some(cu_name) = self.ctx.codeunit_name {
                        self.emit_diag(
                            DiagnosticSeverity::Error,
                            diag_codes::CODEUNIT_THIS_FORBIDDEN,
                            format!("'this.{}' is not valid inside codeunit '{cu_name}'", m.property.name),
                            te.span,
                            Some(format!(
                                "'this' is not bound inside QuickJS codeunits. Use 'self.method(...)' or 'ctx.call(\"{cu_name}\", \"method\", params)'."
                            )),
                        );
                    }
                } else {
                    self.check_member_expr(m);
                }
            }
            AssignmentTarget::ComputedMemberExpression(m) => {
                self.visit_expression(&m.object);
                self.visit_expression(&m.expression);
            }
            AssignmentTarget::TSAsExpression(e) => self.visit_expression(&e.expression),
            AssignmentTarget::TSSatisfiesExpression(e) => self.visit_expression(&e.expression),
            AssignmentTarget::TSNonNullExpression(e) => self.visit_expression(&e.expression),
            _ => {}
        }
    }

    /// Checks `this.<member>` in codeunits and `ctx.<first>[.<second>]` host members.
    /// Returns `true` if `m` was a `ctx.<first>` or `this.<member>` root so callers don't double-report.
    fn check_member_expr(&mut self, m: &StaticMemberExpression<'_>) -> bool {
        if let Expression::ThisExpression(te) = &m.object {
            if let Some(cu_name) = self.ctx.codeunit_name {
                self.emit_diag(
                    DiagnosticSeverity::Error,
                    diag_codes::CODEUNIT_THIS_FORBIDDEN,
                    format!("'this.{}' is not valid inside codeunit '{cu_name}'", m.property.name),
                    oxc_span::Span::new(te.span.start, m.property.span.end),
                    Some(format!(
                        "'this' is not bound inside QuickJS codeunits. Use 'self.{}(...)' or 'ctx.call(\"{cu_name}\", \"{}\", params)' or direct table operations.",
                        m.property.name, m.property.name
                    )),
                );
            }
            return true;
        }
        // Pattern: `ctx.first.second`
        if let Expression::StaticMemberExpression(inner) = &m.object {
            if let Expression::Identifier(root) = &inner.object {
                if root.name == "ctx" {
                    let first = inner.property.name.as_str();
                    let second = m.property.name.as_str();
                    if !host_member_allowed(first, second) {
                        self.emit_diag(
                            DiagnosticSeverity::Error,
                            diag_codes::INVALID_HOST_MEMBER,
                            format!("ctx.{first}.{second} is not a host member"),
                            oxc_span::Span::new(root.span.start, m.property.span.end),
                            Some("Use the members declared in ambient.d.ts.".to_string()),
                        );
                    }
                    return true;
                }
            }
        }
        // Pattern: `ctx.first`
        if let Expression::Identifier(root) = &m.object {
            if root.name == "ctx" {
                let first = m.property.name.as_str();
                if !host_member_allowed(first, "") {
                    self.emit_diag(
                        DiagnosticSeverity::Error,
                        diag_codes::INVALID_HOST_MEMBER,
                        format!("ctx.{first} is not a host member"),
                        oxc_span::Span::new(root.span.start, m.property.span.end),
                        Some("Use the members declared in ambient.d.ts.".to_string()),
                    );
                }
                return true;
            }
        }
        false
    }

    fn assignment_target_is_decimal_field(&self, target: &AssignmentTarget<'_>) -> bool {
        match target {
            AssignmentTarget::StaticMemberExpression(m) => {
                if let Expression::Identifier(obj) = unwrap_ts(&m.object) {
                    if matches!(obj.name.as_str(), "rec" | "xRec" | "this") {
                        return self.ctx.decimal_fields.contains(m.property.name.as_str());
                    }
                    if let Some(decs) = self.lookup_local_decimals(obj.name.as_str()) {
                        return decs.contains(m.property.name.as_str());
                    }
                }
                false
            }
            _ => false,
        }
    }

    fn produces_decimal_obj(&self, expr: &Expression<'_>) -> bool {
        match unwrap_ts(expr) {
            Expression::BinaryExpression(bin) => {
                matches!(
                    bin.operator,
                    BinaryOperator::Addition
                        | BinaryOperator::Subtraction
                        | BinaryOperator::Multiplication
                        | BinaryOperator::Division
                ) && self.is_decimal_binary(bin)
            }
            Expression::UnaryExpression(u) => {
                u.operator == UnaryOperator::UnaryNegation && self.is_decimal_expr(&u.argument)
            }
            Expression::CallExpression(call) => is_ctx_decimal_call(call),
            _ => false,
        }
    }

    fn is_record_decimal_field(&self, expr: &Expression<'_>) -> bool {
        if let Expression::StaticMemberExpression(m) = unwrap_ts(expr) {
            if let Expression::Identifier(obj) = unwrap_ts(&m.object) {
                if matches!(obj.name.as_str(), "rec" | "xRec" | "this") {
                    return self.ctx.decimal_fields.contains(m.property.name.as_str());
                }
                if let Some(decs) = self.lookup_local_decimals(obj.name.as_str()) {
                    return decs.contains(m.property.name.as_str());
                }
            }
        }
        false
    }

    fn is_strict_decimal_operand(&self, expr: &Expression<'_>) -> bool {
        let e = unwrap_ts(expr);
        if self.is_record_decimal_field(e) {
            return true;
        }
        match e {
            Expression::NumericLiteral(_) => true,
            Expression::UnaryExpression(u)
                if matches!(u.operator, UnaryOperator::UnaryNegation | UnaryOperator::UnaryPlus) =>
            {
                self.is_strict_decimal_operand(&u.argument)
            }
            Expression::CallExpression(call) => is_ctx_decimal_call(call),
            Expression::BinaryExpression(bin) => self.is_decimal_binary(bin),
            _ => false,
        }
    }

    fn is_decimal_expr(&self, expr: &Expression<'_>) -> bool {
        let e = unwrap_ts(expr);
        if self.is_record_decimal_field(e) {
            return true;
        }
        match e {
            Expression::CallExpression(call) => is_ctx_decimal_call(call),
            Expression::UnaryExpression(u)
                if matches!(u.operator, UnaryOperator::UnaryNegation | UnaryOperator::UnaryPlus) =>
            {
                self.is_decimal_expr(&u.argument)
            }
            Expression::BinaryExpression(bin) => {
                matches!(
                    bin.operator,
                    BinaryOperator::Addition
                        | BinaryOperator::Subtraction
                        | BinaryOperator::Multiplication
                        | BinaryOperator::Division
                ) && self.is_decimal_binary(bin)
            }
            _ => false,
        }
    }

    /// Walk an expression tree and emit `DECIMAL_LITERAL_INVALID` for every
    /// `ctx.decimal("...")` whose argument fails `is_decimal_literal_text`. Used on decimal-rewrite
    /// early-return paths that would otherwise skip the normal CallExpression visit.
    fn emit_invalid_decimal_literal_diags(&mut self, expr: &Expression<'_>) {
        match unwrap_ts(expr) {
            Expression::CallExpression(call) => {
                if is_ctx_decimal_call(call)
                    && let Some(arg) = call.arguments.first().and_then(|a| a.as_expression())
                    && let Expression::StringLiteral(s) = unwrap_ts(arg)
                    && !is_decimal_literal_text(s.value.as_str())
                {
                    self.emit_diag(
                        DiagnosticSeverity::Error,
                        diag_codes::DECIMAL_LITERAL_INVALID,
                        format!("ctx.decimal(\"{}\") is not a decimal number", s.value.as_str()),
                        s.span,
                        Some(
                            "Write digits with an optional sign and fraction, e.g. ctx.decimal(\"-150.50\")."
                                .to_string(),
                        ),
                    );
                }
                for arg in &call.arguments {
                    if let Some(inner) = arg.as_expression() {
                        self.emit_invalid_decimal_literal_diags(inner);
                    }
                }
            }
            Expression::BinaryExpression(bin) => {
                self.emit_invalid_decimal_literal_diags(&bin.left);
                self.emit_invalid_decimal_literal_diags(&bin.right);
            }
            Expression::LogicalExpression(le) => {
                self.emit_invalid_decimal_literal_diags(&le.left);
                self.emit_invalid_decimal_literal_diags(&le.right);
            }
            Expression::UnaryExpression(u) => self.emit_invalid_decimal_literal_diags(&u.argument),
            Expression::ParenthesizedExpression(p) => {
                self.emit_invalid_decimal_literal_diags(&p.expression)
            }
            Expression::ConditionalExpression(c) => {
                self.emit_invalid_decimal_literal_diags(&c.test);
                self.emit_invalid_decimal_literal_diags(&c.consequent);
                self.emit_invalid_decimal_literal_diags(&c.alternate);
            }
            Expression::StaticMemberExpression(m) => {
                self.emit_invalid_decimal_literal_diags(&m.object)
            }
            Expression::ComputedMemberExpression(m) => {
                self.emit_invalid_decimal_literal_diags(&m.object);
                self.emit_invalid_decimal_literal_diags(&m.expression);
            }
            Expression::ChainExpression(c) => match &c.expression {
                oxc_ast::ast::ChainElement::StaticMemberExpression(m) => {
                    self.emit_invalid_decimal_literal_diags(&m.object);
                }
                oxc_ast::ast::ChainElement::ComputedMemberExpression(m) => {
                    self.emit_invalid_decimal_literal_diags(&m.object);
                    self.emit_invalid_decimal_literal_diags(&m.expression);
                }
                // Optional-call chains are rare in validate guards; the normal visit path still covers them.
                _ => {}
            },
            _ => {}
        }
    }

    fn is_decimal_binary(&self, bin: &BinaryExpression<'_>) -> bool {
        let is_equality = matches!(
            bin.operator,
            BinaryOperator::Equality
                | BinaryOperator::StrictEquality
                | BinaryOperator::Inequality
                | BinaryOperator::StrictInequality
        );
        if is_equality && (is_null_or_undefined(&bin.left) || is_null_or_undefined(&bin.right)) {
            return false;
        }
        let supported_op = is_equality
            || matches!(
                bin.operator,
                BinaryOperator::Addition
                    | BinaryOperator::Subtraction
                    | BinaryOperator::Multiplication
                    | BinaryOperator::Division
                    | BinaryOperator::LessThan
                    | BinaryOperator::LessEqualThan
                    | BinaryOperator::GreaterThan
                    | BinaryOperator::GreaterEqualThan
            );
        if !supported_op {
            return false;
        }
        self.is_decimal_expr(&bin.left) || self.is_decimal_expr(&bin.right)
    }

    fn render_decimal_expr(&self, expr: &Expression<'_>, outermost: bool, mixed: &mut bool) -> String {
        match expr {
            Expression::ParenthesizedExpression(p) => {
                return self.render_decimal_expr(&p.expression, outermost, mixed);
            }
            Expression::TSAsExpression(e) => {
                return self.render_decimal_expr(&e.expression, outermost, mixed);
            }
            Expression::TSSatisfiesExpression(e) => {
                return self.render_decimal_expr(&e.expression, outermost, mixed);
            }
            Expression::TSNonNullExpression(e) => {
                return self.render_decimal_expr(&e.expression, outermost, mixed);
            }
            Expression::TSTypeAssertion(e) => {
                return self.render_decimal_expr(&e.expression, outermost, mixed);
            }
            Expression::UnaryExpression(u)
                if u.operator == UnaryOperator::UnaryNegation && self.is_decimal_expr(&u.argument) =>
            {
                let inner = self.render_decimal_expr(&u.argument, false, mixed);
                let core = format!("ctx.decimal(0).sub({inner})");
                return if outermost { format!("{core}.toString()") } else { core };
            }
            Expression::BinaryExpression(bin) if self.is_decimal_binary(bin) => {
                let lhs = self.render_decimal_expr(&bin.left, false, mixed);
                let rhs = self.render_decimal_expr(&bin.right, false, mixed);
                let is_eq_op = matches!(
                    bin.operator,
                    BinaryOperator::Equality
                        | BinaryOperator::StrictEquality
                        | BinaryOperator::Inequality
                        | BinaryOperator::StrictInequality
                );
                if !is_eq_op
                    && (!self.is_strict_decimal_operand(&bin.left)
                        || !self.is_strict_decimal_operand(&bin.right))
                {
                    *mixed = true;
                }
                let lhs_wrapped = if self.produces_decimal_obj(&bin.left) {
                    lhs.clone()
                } else {
                    format!("ctx.decimal({lhs})")
                };
                match bin.operator {
                    BinaryOperator::Addition => {
                        let core = format!("{lhs_wrapped}.add({rhs})");
                        return if outermost { format!("{core}.toString()") } else { core };
                    }
                    BinaryOperator::Subtraction => {
                        let core = format!("{lhs_wrapped}.sub({rhs})");
                        return if outermost { format!("{core}.toString()") } else { core };
                    }
                    BinaryOperator::Multiplication => {
                        let core = format!("{lhs_wrapped}.mul({rhs})");
                        return if outermost { format!("{core}.toString()") } else { core };
                    }
                    BinaryOperator::Division => {
                        let core = format!("{lhs_wrapped}.div({rhs})");
                        return if outermost { format!("{core}.toString()") } else { core };
                    }
                    BinaryOperator::LessThan => return format!("{lhs_wrapped}.lt({rhs})"),
                    BinaryOperator::LessEqualThan => return format!("{lhs_wrapped}.lte({rhs})"),
                    BinaryOperator::GreaterThan => return format!("{lhs_wrapped}.gt({rhs})"),
                    BinaryOperator::GreaterEqualThan => return format!("{lhs_wrapped}.gte({rhs})"),
                    BinaryOperator::Equality | BinaryOperator::StrictEquality => {
                        return format!("({lhs} != null && {rhs} != null && {lhs_wrapped}.eq({rhs}))");
                    }
                    BinaryOperator::Inequality | BinaryOperator::StrictInequality => {
                        return format!("({lhs} == null || {rhs} == null || !{lhs_wrapped}.eq({rhs}))");
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        if let Some((s, e)) = self.pre_span(expr.span()) {
            self.pre_source[s..e].trim().to_string()
        } else {
            "0".to_string()
        }
    }
}

fn is_null_or_undefined(expr: &Expression<'_>) -> bool {
    matches!(unwrap_ts(expr), Expression::NullLiteral(_))
        || matches!(unwrap_ts(expr), Expression::Identifier(id) if id.name == "undefined")
}

fn wasm_ineligible_diag(ctx: &ScriptContext<'_>, reason: &str) -> CompilerDiagnosticIR {
    let m_name = ctx.method_name.unwrap_or("run");
    let cu_owner = ctx.codeunit_name.unwrap_or("Codeunit");
    CompilerDiagnosticIR {
        severity: DiagnosticSeverity::Error,
        code: diag_codes::WASM_INELIGIBLE.to_string(),
        message: format!("Method '{m_name}' on '{cu_owner}' marked @wasm cannot compile to WASM: {reason}"),
        line: ctx.body_line.max(1) as usize,
        column: ctx.body_column.max(1) as usize,
        end_line: ctx.body_line.max(1) as usize,
        end_column: ctx.body_column.max(1) as usize + m_name.len().max(1),
        hint: Some(
            "Restrict @wasm kernels to i32/i64/f32/f64 parameters and pure numeric math without Decimal, strings, objects, or ctx.* calls."
                .to_string(),
        ),
        ..Default::default()
    }
}

fn oxc_span_source(span: oxc_span::Span, pre_source: &str) -> String {
    if let Some((s, e)) = to_pre_span(span, pre_source.len()) {
        pre_source[s..e].trim().to_string()
    } else {
        String::new()
    }
}

fn oxc_arg_ident_or_str(arg: &Argument<'_>, pre_source: &str) -> String {
    if let Some(expr) = arg.as_expression() {
        match unwrap_ts(expr) {
            Expression::Identifier(id) => return id.name.as_str().to_string(),
            Expression::StringLiteral(s) => return s.value.as_str().to_string(),
            other => return oxc_span_source(other.span(), pre_source),
        }
    }
    oxc_span_source(arg.span(), pre_source)
}

fn extract_actions_from_oxc(stmts: &[Statement<'_>], pre_source: &str) -> Vec<ActionIR> {
    let mut actions = Vec::new();
    for stmt in stmts {
        match stmt {
            Statement::TSInterfaceDeclaration(_)
            | Statement::TSTypeAliasDeclaration(_)
            | Statement::TSNamespaceDeclaration(_)
            | Statement::TSExternalModuleDeclaration(_)
            | Statement::TSGlobalDeclaration(_)
            | Statement::EmptyStatement(_) => {}
            Statement::BlockStatement(b) => {
                actions.extend(extract_actions_from_oxc(&b.body, pre_source));
            }
            Statement::ExpressionStatement(es) => {
                match unwrap_ts(&es.expression) {
                    Expression::CallExpression(call) => match unwrap_ts(&call.callee) {
                        Expression::Identifier(fn_id) => {
                            let fn_name = fn_id.name.as_str();
                            if fn_name.eq_ignore_ascii_case("validateRequired")
                                || fn_name.eq_ignore_ascii_case("validate")
                            {
                                if let Some(arg0) = call.arguments.first() {
                                    actions.push(ActionIR::ValidateRequired {
                                        field: oxc_arg_ident_or_str(arg0, pre_source),
                                        location: None,
                                    });
                                }
                            } else if fn_name.eq_ignore_ascii_case("assert") {
                                if let Some(arg0) = call.arguments.first() {
                                    let condition = oxc_span_source(arg0.span(), pre_source);
                                    let message = call
                                        .arguments
                                        .get(1)
                                        .map(|a| oxc_arg_ident_or_str(a, pre_source))
                                        .unwrap_or_else(|| format!("Assertion '{}' failed", condition));
                                    actions.push(ActionIR::Assert {
                                        condition,
                                        message,
                                        location: None,
                                    });
                                }
                            } else if fn_name.eq_ignore_ascii_case("hashPassword")
                                || fn_name.eq_ignore_ascii_case("hashField")
                            {
                                let source_field = call
                                    .arguments
                                    .first()
                                    .map(|a| oxc_arg_ident_or_str(a, pre_source))
                                    .unwrap_or_else(|| "password".to_string());
                                let target_field = call
                                    .arguments
                                    .get(1)
                                    .map(|a| oxc_arg_ident_or_str(a, pre_source))
                                    .unwrap_or_else(|| "passwordHash".to_string());
                                actions.push(ActionIR::HashPassword {
                                    source_field,
                                    target_field,
                                    location: None,
                                });
                            } else if fn_name.eq_ignore_ascii_case("logAudit")
                                || fn_name.eq_ignore_ascii_case("audit")
                            {
                                if let Some(arg0) = call.arguments.first() {
                                    actions.push(ActionIR::LogAudit {
                                        message: oxc_arg_ident_or_str(arg0, pre_source),
                                        location: None,
                                    });
                                }
                            } else if fn_name.eq_ignore_ascii_case("getRecord") && call.arguments.len() >= 3 {
                                let table = oxc_arg_ident_or_str(&call.arguments[0], pre_source);
                                let filter = oxc_arg_ident_or_str(&call.arguments[1], pre_source);
                                let target_buffer = oxc_arg_ident_or_str(&call.arguments[2], pre_source);
                                actions.push(ActionIR::GetRecord {
                                    table,
                                    filter,
                                    target_buffer,
                                    location: None,
                                });
                            } else if fn_name.eq_ignore_ascii_case("callProcedure")
                                && call.arguments.len() >= 2
                            {
                                let codeunit = oxc_arg_ident_or_str(&call.arguments[0], pre_source);
                                let method = oxc_arg_ident_or_str(&call.arguments[1], pre_source);
                                actions.push(ActionIR::CallProcedure {
                                    codeunit,
                                    method,
                                    location: None,
                                });
                            } else {
                                actions.push(ActionIR::NotLowered {
                                    kind: "call".to_string(),
                                });
                            }
                        }
                        Expression::StaticMemberExpression(m) => {
                            if let Expression::Identifier(cu_id) = unwrap_ts(&m.object) {
                                actions.push(ActionIR::CallProcedure {
                                    codeunit: cu_id.name.as_str().to_string(),
                                    method: m.property.name.as_str().to_string(),
                                    location: None,
                                });
                            } else {
                                actions.push(ActionIR::NotLowered {
                                    kind: "call".to_string(),
                                });
                            }
                        }
                        _ => actions.push(ActionIR::NotLowered {
                            kind: "call".to_string(),
                        }),
                    },
                    Expression::AssignmentExpression(assign) => {
                        let field = match &assign.left {
                            AssignmentTarget::AssignmentTargetIdentifier(id) => {
                                id.name.as_str().to_string()
                            }
                            AssignmentTarget::StaticMemberExpression(m) => {
                                if let Expression::Identifier(obj) = unwrap_ts(&m.object) {
                                    if obj.name == "this" {
                                        m.property.name.as_str().to_string()
                                    } else {
                                        format!("{}.{}", obj.name, m.property.name)
                                    }
                                } else {
                                    m.property.name.as_str().to_string()
                                }
                            }
                            _ => oxc_span_source(assign.left.span(), pre_source),
                        };
                        let value_expr = oxc_span_source(assign.right.span(), pre_source);
                        actions.push(ActionIR::SetField {
                            field,
                            value_expr,
                            location: None,
                        });
                    }
                    _ => actions.push(ActionIR::NotLowered {
                        kind: "expression".to_string(),
                    }),
                }
            }
            Statement::IfStatement(is) => {
                let condition = oxc_span_source(is.test.span(), pre_source);
                let then_branch = match &is.consequent {
                    Statement::BlockStatement(b) => extract_actions_from_oxc(&b.body, pre_source),
                    other => extract_actions_from_oxc(std::slice::from_ref(other), pre_source),
                };
                let else_branch = is.alternate.as_ref().map(|alt| match alt {
                    Statement::BlockStatement(b) => extract_actions_from_oxc(&b.body, pre_source),
                    other => extract_actions_from_oxc(std::slice::from_ref(other), pre_source),
                });
                actions.push(ActionIR::IfElse {
                    condition,
                    then_branch,
                    else_branch,
                    location: None,
                });
            }
            Statement::ReturnStatement(_) => actions.push(ActionIR::NotLowered {
                kind: "return".to_string(),
            }),
            Statement::VariableDeclaration(_) => actions.push(ActionIR::NotLowered {
                kind: "declaration".to_string(),
            }),
            _ => actions.push(ActionIR::NotLowered {
                kind: "expression".to_string(),
            }),
        }
    }
    actions
}

fn oxc_stmt_is_error_guard(stmt: &Statement<'_>) -> bool {
    match stmt {
        Statement::ThrowStatement(_) => true,
        Statement::BlockStatement(b) => b.body.iter().any(oxc_stmt_is_error_guard),
        Statement::ExpressionStatement(es) => matches!(
            unwrap_ts(&es.expression),
            Expression::CallExpression(c)
                if matches!(unwrap_ts(&c.callee), Expression::Identifier(id) if matches!(id.name.as_str(), "error" | "throw"))
        ),
        _ => false,
    }
}

fn oxc_check_atom(expr: &Expression<'_>, col_sql: &str) -> Option<String> {
    match unwrap_ts(expr) {
        Expression::Identifier(id) => {
            if matches!(id.name.as_str(), "val" | "value") {
                Some(format!("\"{col_sql}\""))
            } else {
                Some(format!("\"{}\"", crate::to_snake_case(id.name.as_str())))
            }
        }
        Expression::StaticMemberExpression(m) => {
            if let Expression::Identifier(obj) = unwrap_ts(&m.object) {
                if matches!(obj.name.as_str(), "rec" | "this") {
                    return Some(format!("\"{}\"", crate::to_snake_case(m.property.name.as_str())));
                }
            }
            Some(format!("\"{}\"", crate::to_snake_case(m.property.name.as_str())))
        }
        Expression::NumericLiteral(n) => Some(
            n.raw
                .as_ref()
                .map(|r| r.as_str().to_string())
                .unwrap_or_else(|| n.value.to_string()),
        ),
        Expression::StringLiteral(s) => {
            Some(format!("'{}'", s.value.as_str().replace('\'', "''")))
        }
        Expression::BooleanLiteral(b) => Some(if b.value {
            "TRUE".to_string()
        } else {
            "FALSE".to_string()
        }),
        Expression::CallExpression(c) if is_ctx_decimal_call(c) => {
            let arg = c.arguments.first()?.as_expression()?;
            match unwrap_ts(arg) {
                Expression::StringLiteral(s) if is_decimal_literal_text(s.value.as_str()) => {
                    Some(s.value.as_str().to_string())
                }
                Expression::StringLiteral(_) => None,
                Expression::NumericLiteral(n) => Some(
                    n.raw
                        .as_ref()
                        .map(|r| r.as_str().to_string())
                        .unwrap_or_else(|| n.value.to_string()),
                ),
                other => oxc_check_atom(other, col_sql),
            }
        }
        Expression::UnaryExpression(u) if u.operator == UnaryOperator::UnaryNegation => {
            Some(format!("-{}", oxc_check_atom(&u.argument, col_sql)?))
        }
        Expression::BinaryExpression(bin)
            if matches!(
                bin.operator,
                BinaryOperator::Addition
                    | BinaryOperator::Subtraction
                    | BinaryOperator::Multiplication
                    | BinaryOperator::Division
            ) =>
        {
            let l = oxc_check_atom(&bin.left, col_sql)?;
            let r = oxc_check_atom(&bin.right, col_sql)?;
            let op = match bin.operator {
                BinaryOperator::Addition => "+",
                BinaryOperator::Subtraction => "-",
                BinaryOperator::Multiplication => "*",
                BinaryOperator::Division => "/",
                _ => return None,
            };
            Some(format!("({l} {op} {r})"))
        }
        _ => None,
    }
}

fn oxc_expr_to_sql_check(expr: &Expression<'_>, negate: bool, col_sql: &str) -> Option<String> {
    match unwrap_ts(expr) {
        Expression::UnaryExpression(u) if u.operator == UnaryOperator::LogicalNot => {
            oxc_expr_to_sql_check(&u.argument, !negate, col_sql)
        }
        Expression::LogicalExpression(le) => {
            let l = oxc_expr_to_sql_check(&le.left, negate, col_sql)?;
            let r = oxc_expr_to_sql_check(&le.right, negate, col_sql)?;
            let op = match (le.operator, negate) {
                (LogicalOperator::And, false) | (LogicalOperator::Or, true) => "AND",
                (LogicalOperator::Or, false) | (LogicalOperator::And, true) => "OR",
                _ => return None,
            };
            Some(format!("({l} {op} {r})"))
        }
        Expression::BinaryExpression(bin) => {
            if matches!(
                bin.operator,
                BinaryOperator::Equality
                    | BinaryOperator::StrictEquality
                    | BinaryOperator::Inequality
                    | BinaryOperator::StrictInequality
            ) && (matches!(unwrap_ts(&bin.left), Expression::NullLiteral(_))
                || matches!(unwrap_ts(&bin.right), Expression::NullLiteral(_)))
            {
                let target = if matches!(unwrap_ts(&bin.right), Expression::NullLiteral(_)) {
                    &bin.left
                } else {
                    &bin.right
                };
                let atom = oxc_check_atom(target, col_sql)?;
                let is_eq = matches!(bin.operator, BinaryOperator::Equality | BinaryOperator::StrictEquality);
                let pred = if is_eq ^ negate { "IS NULL" } else { "IS NOT NULL" };
                return Some(format!("{atom} {pred}"));
            }
            let op_str = match (bin.operator, negate) {
                (BinaryOperator::LessThan, false) | (BinaryOperator::GreaterEqualThan, true) => "<",
                (BinaryOperator::LessEqualThan, false) | (BinaryOperator::GreaterThan, true) => "<=",
                (BinaryOperator::GreaterThan, false) | (BinaryOperator::LessEqualThan, true) => ">",
                (BinaryOperator::GreaterEqualThan, false) | (BinaryOperator::LessThan, true) => ">=",
                (BinaryOperator::Equality | BinaryOperator::StrictEquality, false)
                | (BinaryOperator::Inequality | BinaryOperator::StrictInequality, true) => "=",
                (BinaryOperator::Inequality | BinaryOperator::StrictInequality, false)
                | (BinaryOperator::Equality | BinaryOperator::StrictEquality, true) => "<>",
                _ => return None,
            };
            let l = oxc_check_atom(&bin.left, col_sql)?;
            let r = oxc_check_atom(&bin.right, col_sql)?;
            Some(format!("({l} {op_str} {r})"))
        }
        other if !negate => oxc_check_atom(other, col_sql),
        other => oxc_check_atom(other, col_sql).map(|s| format!("NOT ({s})")),
    }
}

fn extract_check_sql_from_oxc(stmts: &[Statement<'_>], col_sql: &str) -> Option<String> {
    if stmts.len() != 1 {
        return None;
    }
    match &stmts[0] {
        Statement::IfStatement(is) if is.alternate.is_none() && oxc_stmt_is_error_guard(&is.consequent) => {
            oxc_expr_to_sql_check(&is.test, true, col_sql)
        }
        Statement::ExpressionStatement(es) => {
            if matches!(
                unwrap_ts(&es.expression),
                Expression::CallExpression(c)
                    if matches!(unwrap_ts(&c.callee), Expression::Identifier(id) if matches!(id.name.as_str(), "error" | "throw"))
            ) {
                return None;
            }
            oxc_expr_to_sql_check(&es.expression, false, col_sql)
        }
        _ => None,
    }
}

fn unwrap_ts<'a>(mut expr: &'a Expression<'a>) -> &'a Expression<'a> {
    loop {
        match expr {
            Expression::ParenthesizedExpression(p) => expr = &p.expression,
            Expression::TSAsExpression(e) => expr = &e.expression,
            Expression::TSSatisfiesExpression(e) => expr = &e.expression,
            Expression::TSNonNullExpression(e) => expr = &e.expression,
            Expression::TSTypeAssertion(e) => expr = &e.expression,
            _ => return expr,
        }
    }
}

/// Decimal literal grammar accepted by `ctx.decimal("...")`: `^-?\d+(\.\d+)?$`.
pub(crate) fn is_decimal_literal_text(text: &str) -> bool {
    let digits = text.strip_prefix('-').unwrap_or(text);
    let (int_part, frac_part) = match digits.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (digits, None),
    };
    !int_part.is_empty()
        && int_part.bytes().all(|b| b.is_ascii_digit())
        && frac_part.is_none_or(|f| !f.is_empty() && f.bytes().all(|b| b.is_ascii_digit()))
}

fn is_ctx_decimal_call(call: &CallExpression<'_>) -> bool {
    if let Expression::StaticMemberExpression(m) = &call.callee {
        if m.property.name == "decimal" {
            if let Expression::Identifier(obj) = &m.object {
                return obj.name == "ctx";
            }
        }
    }
    false
}

struct HoistGet {
    call_span: oxc_span::Span,
    model: String,
    field: String,
}

fn collect_hoistable_gets_in_stmt(
    stmt: &Statement<'_>,
    loop_var: &str,
    out: &mut Vec<HoistGet>,
    unhoisted: &mut usize,
) {
    match stmt {
        Statement::BlockStatement(b) => {
            for s in &b.body {
                collect_hoistable_gets_in_stmt(s, loop_var, out, unhoisted);
            }
        }
        Statement::VariableDeclaration(vd) => {
            for decl in &vd.declarations {
                if let Some(init) = &decl.init {
                    collect_hoistable_gets_in_expr(init, loop_var, out, unhoisted);
                }
            }
        }
        Statement::ExpressionStatement(es) => {
            collect_hoistable_gets_in_expr(&es.expression, loop_var, out, unhoisted);
        }
        Statement::ReturnStatement(rs) => {
            if let Some(arg) = &rs.argument {
                collect_hoistable_gets_in_expr(arg, loop_var, out, unhoisted);
            }
        }
        Statement::IfStatement(is) => {
            collect_hoistable_gets_in_expr(&is.test, loop_var, out, unhoisted);
            collect_hoistable_gets_in_stmt(&is.consequent, loop_var, out, unhoisted);
            if let Some(alt) = &is.alternate {
                collect_hoistable_gets_in_stmt(alt, loop_var, out, unhoisted);
            }
        }
        Statement::ForOfStatement(inner) => {
            *unhoisted += count_direct_gets_in_stmt(&inner.body);
        }
        Statement::ForStatement(inner) => {
            *unhoisted += count_direct_gets_in_stmt(&inner.body);
        }
        Statement::WhileStatement(inner) => {
            *unhoisted += count_direct_gets_in_stmt(&inner.body);
        }
        _ => {}
    }
}

fn collect_hoistable_gets_in_expr(
    expr: &Expression<'_>,
    loop_var: &str,
    out: &mut Vec<HoistGet>,
    unhoisted: &mut usize,
) {
    match unwrap_ts(expr) {
        Expression::CallExpression(call) => {
            if let Expression::StaticMemberExpression(m) = &call.callee {
                if m.property.name == "get" && call.arguments.len() == 1 {
                    if let Some(model_name) = extract_model_name(&m.object) {
                        if let Some(arg_expr) = call.arguments[0].as_expression() {
                            if let Expression::StaticMemberExpression(arg_mem) = unwrap_ts(arg_expr) {
                                if let Expression::Identifier(id) = unwrap_ts(&arg_mem.object) {
                                    if id.name == loop_var {
                                        out.push(HoistGet {
                                            call_span: call.span,
                                            model: model_name,
                                            field: arg_mem.property.name.as_str().to_string(),
                                        });
                                        return;
                                    }
                                }
                            }
                        }
                        *unhoisted += 1;
                    }
                }
            }
            collect_hoistable_gets_in_expr(&call.callee, loop_var, out, unhoisted);
            for arg in &call.arguments {
                if let Some(e) = arg.as_expression() {
                    collect_hoistable_gets_in_expr(e, loop_var, out, unhoisted);
                }
            }
        }
        Expression::BinaryExpression(b) => {
            collect_hoistable_gets_in_expr(&b.left, loop_var, out, unhoisted);
            collect_hoistable_gets_in_expr(&b.right, loop_var, out, unhoisted);
        }
        Expression::LogicalExpression(l) => {
            collect_hoistable_gets_in_expr(&l.left, loop_var, out, unhoisted);
            collect_hoistable_gets_in_expr(&l.right, loop_var, out, unhoisted);
        }
        Expression::AssignmentExpression(a) => {
            collect_hoistable_gets_in_expr(&a.right, loop_var, out, unhoisted);
        }
        Expression::ConditionalExpression(c) => {
            collect_hoistable_gets_in_expr(&c.test, loop_var, out, unhoisted);
            collect_hoistable_gets_in_expr(&c.consequent, loop_var, out, unhoisted);
            collect_hoistable_gets_in_expr(&c.alternate, loop_var, out, unhoisted);
        }
        Expression::ObjectExpression(o) => {
            for p in &o.properties {
                if let ObjectPropertyKind::ObjectProperty(prop) = p {
                    collect_hoistable_gets_in_expr(&prop.value, loop_var, out, unhoisted);
                }
            }
        }
        Expression::ArrayExpression(a) => {
            for el in &a.elements {
                if let Some(e) = el.as_expression() {
                    collect_hoistable_gets_in_expr(e, loop_var, out, unhoisted);
                }
            }
        }
        _ => {}
    }
}

fn extract_model_name(obj: &Expression<'_>) -> Option<String> {
    match unwrap_ts(obj) {
        Expression::Identifier(id)
            if id.name.chars().next().is_some_and(|c| c.is_ascii_uppercase()) =>
        {
            Some(id.name.as_str().to_string())
        }
        Expression::StaticMemberExpression(m) => {
            let name = m.property.name.as_str();
            if !name.chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
                return None;
            }
            match unwrap_ts(&m.object) {
                Expression::Identifier(root) if root.name == "models" => {
                    Some(format!("models.{name}"))
                }
                Expression::StaticMemberExpression(ctx_db) => {
                    if let Expression::Identifier(root) = unwrap_ts(&ctx_db.object) {
                        if root.name == "ctx" && ctx_db.property.name == "db" {
                            return Some(format!("ctx.db.{name}"));
                        }
                    }
                    None
                }
                _ => None,
            }
        }
        _ => None,
    }
}

fn count_direct_gets_in_stmt(stmt: &Statement<'_>) -> usize {
    match stmt {
        Statement::BlockStatement(b) => b.body.iter().map(count_direct_gets_in_stmt).sum(),
        Statement::VariableDeclaration(vd) => vd
            .declarations
            .iter()
            .filter_map(|d| d.init.as_ref())
            .map(count_direct_gets_in_expr)
            .sum(),
        Statement::ExpressionStatement(es) => count_direct_gets_in_expr(&es.expression),
        Statement::IfStatement(is) => {
            count_direct_gets_in_expr(&is.test)
                + count_direct_gets_in_stmt(&is.consequent)
                + is.alternate.as_ref().map(count_direct_gets_in_stmt).unwrap_or(0)
        }
        _ => 0,
    }
}

fn count_direct_gets_in_expr(expr: &Expression<'_>) -> usize {
    match unwrap_ts(expr) {
        Expression::CallExpression(call) => {
            let self_hit = if let Expression::StaticMemberExpression(m) = &call.callee {
                usize::from(m.property.name == "get" && extract_model_name(&m.object).is_some())
            } else {
                0
            };
            self_hit
                + call
                    .arguments
                    .iter()
                    .filter_map(|a| a.as_expression())
                    .map(count_direct_gets_in_expr)
                    .sum::<usize>()
        }
        _ => 0,
    }
}

// ----------------------------------------------------
// OPT-IN @pushdown AST LOWERING
// ----------------------------------------------------

fn lower_pushdown_stmts(
    stmts: &[Statement<'_>],
    pre_source: &str,
    raw: &str,
    deltas: &[OffsetDelta],
    ctx: &ScriptContext<'_>,
) -> Result<Vec<PushdownStmtIR>, CompilerDiagnosticIR> {
    let mut out = Vec::new();
    for stmt in stmts {
        out.push(lower_pushdown_stmt(stmt, pre_source, raw, deltas, ctx)?);
    }
    Ok(out)
}

fn pushdown_err(
    span: oxc_span::Span,
    reason: String,
    pre_len: usize,
    raw: &str,
    deltas: &[OffsetDelta],
    ctx: &ScriptContext<'_>,
) -> CompilerDiagnosticIR {
    let (pre_s, pre_e) = to_pre_span(span, pre_len).unwrap_or((0, 0));
    let orig_s = map_pre_to_orig(deltas, pre_s).min(raw.len());
    let orig_e = map_pre_to_orig(deltas, pre_e).min(raw.len());
    let (line, column) = orig_offset_to_file_coords(raw, ctx.body_line, ctx.body_column, orig_s);
    let (end_line, end_column) = orig_offset_to_file_coords(raw, ctx.body_line, ctx.body_column, orig_e);
    let cu_prefix = ctx.codeunit_name.unwrap_or("Method");
    CompilerDiagnosticIR {
        severity: DiagnosticSeverity::Error,
        code: diag_codes::PUSHDOWN_INELIGIBLE.to_string(),
        message: format!("Method on '{cu_prefix}' cannot run entirely inside PostgreSQL: {reason}"),
        line,
        column,
        end_line,
        end_column: end_column.max(column + 1),
        hint: Some("Remove @pushdown, or keep the body to assignments, comparisons, testField, and ctx.audit.log.".to_string()),
        ..Default::default()
    }
}

fn lower_pushdown_stmt(
    stmt: &Statement<'_>,
    pre_source: &str,
    raw: &str,
    deltas: &[OffsetDelta],
    ctx: &ScriptContext<'_>,
) -> Result<PushdownStmtIR, CompilerDiagnosticIR> {
    let err = |sp: oxc_span::Span, msg: &str| {
        pushdown_err(sp, msg.to_string(), pre_source.len(), raw, deltas, ctx)
    };
    match stmt {
        Statement::ReturnStatement(_) => Ok(PushdownStmtIR::Return),
        Statement::ThrowStatement(ts) => {
            if let Expression::NewExpression(ne) = unwrap_ts(&ts.argument) {
                if let Expression::Identifier(id) = unwrap_ts(&ne.callee) {
                    if id.name == "Error" {
                        if let Some(arg) = ne.arguments.first().and_then(|a| a.as_expression()) {
                            if let Expression::StringLiteral(sl) = unwrap_ts(arg) {
                                return Ok(PushdownStmtIR::ThrowError {
                                    message: sl.value.as_str().to_string(),
                                });
                            }
                        }
                    }
                }
            }
            Err(err(ts.span, "throw requires `throw new Error(\"message\")`"))
        }
        Statement::IfStatement(is) => {
            let cond = lower_pushdown_cond(&is.test)
                .map_err(|m| err(is.test.span(), &m))?;
            let then_branch = match &is.consequent {
                Statement::BlockStatement(b) => {
                    lower_pushdown_stmts(&b.body, pre_source, raw, deltas, ctx)?
                }
                other => vec![lower_pushdown_stmt(other, pre_source, raw, deltas, ctx)?],
            };
            let else_branch = match &is.alternate {
                Some(Statement::BlockStatement(b)) => {
                    lower_pushdown_stmts(&b.body, pre_source, raw, deltas, ctx)?
                }
                Some(other) => vec![lower_pushdown_stmt(other, pre_source, raw, deltas, ctx)?],
                None => Vec::new(),
            };
            Ok(PushdownStmtIR::IfElse {
                condition: cond,
                then_branch,
                else_branch,
            })
        }
        Statement::ExpressionStatement(es) => match unwrap_ts(&es.expression) {
            Expression::AssignmentExpression(ae) => {
                if let AssignmentTarget::StaticMemberExpression(m) = &ae.left {
                    if let Expression::Identifier(obj) = unwrap_ts(&m.object) {
                        if obj.name == "rec" || obj.name == "this" {
                            let val = lower_pushdown_val(&ae.right)
                                .map_err(|msg| err(ae.right.span(), &msg))?;
                            return Ok(PushdownStmtIR::SetField {
                                field: m.property.name.as_str().to_string(),
                                value: val,
                            });
                        }
                    }
                }
                Err(err(es.span, "only `rec.<field> = <literal>` assignments are translatable"))
            }
            Expression::CallExpression(call) => {
                match &call.callee {
                    Expression::Identifier(id) if id.name == "error" => {
                        let msg = first_string_arg(call)
                            .ok_or_else(|| err(call.span, "error(\"...\") requires a string literal"))?;
                        Ok(PushdownStmtIR::ThrowError { message: msg })
                    }
                    Expression::Identifier(id) if id.name == "assert" => {
                        let cond_e = call.arguments.first().and_then(|a| a.as_expression())
                            .ok_or_else(|| err(call.span, "assert requires condition and message"))?;
                        let cond = lower_pushdown_cond(cond_e)
                            .map_err(|m| err(cond_e.span(), &m))?;
                        let msg = call.arguments.get(1).and_then(|a| a.as_expression())
                            .and_then(|e| match unwrap_ts(e) {
                                Expression::StringLiteral(s) => Some(s.value.as_str().to_string()),
                                _ => None,
                            })
                            .ok_or_else(|| err(call.span, "assert requires a string literal message"))?;
                        Ok(PushdownStmtIR::Assert { condition: cond, message: msg })
                    }
                    Expression::StaticMemberExpression(m) => {
                        if let Expression::Identifier(obj) = unwrap_ts(&m.object) {
                            if obj.name == "ctx" && m.property.name == "assert" {
                                let cond_e = call.arguments.first().and_then(|a| a.as_expression())
                                    .ok_or_else(|| err(call.span, "ctx.assert requires condition and message"))?;
                                let cond = lower_pushdown_cond(cond_e)
                                    .map_err(|m| err(cond_e.span(), &m))?;
                                let msg = call.arguments.get(1).and_then(|a| a.as_expression())
                                    .and_then(|e| match unwrap_ts(e) {
                                        Expression::StringLiteral(s) => Some(s.value.as_str().to_string()),
                                        _ => None,
                                    })
                                    .ok_or_else(|| err(call.span, "ctx.assert requires a string literal message"))?;
                                return Ok(PushdownStmtIR::Assert { condition: cond, message: msg });
                            }
                            if obj.name == "rec" {
                                match m.property.name.as_str() {
                                    "testNotEmpty" => {
                                        let field = first_string_arg(call).ok_or_else(|| {
                                            err(call.span, "rec.testNotEmpty requires a string field name")
                                        })?;
                                        return Ok(PushdownStmtIR::TestNotEmpty { field });
                                    }
                                    "testPositive" => {
                                        let field = first_string_arg(call).ok_or_else(|| {
                                            err(call.span, "rec.testPositive requires a string field name")
                                        })?;
                                        return Ok(PushdownStmtIR::TestPositive { field });
                                    }
                                    "testField" => {
                                        let field = first_string_arg(call).ok_or_else(|| {
                                            err(call.span, "rec.testField requires a field name")
                                        })?;
                                        let expected = call.arguments.get(1).and_then(|a| a.as_expression()).and_then(|e| {
                                            match unwrap_ts(e) {
                                                Expression::StringLiteral(s) => Some(s.value.as_str().to_string()),
                                                _ => None,
                                            }
                                        });
                                        return Ok(PushdownStmtIR::TestField { field, expected });
                                    }
                                    _ => {}
                                }
                            }
                        }
                        if let Expression::StaticMemberExpression(ctx_audit) = unwrap_ts(&m.object) {
                            if let Expression::Identifier(root) = unwrap_ts(&ctx_audit.object) {
                                if root.name == "ctx" && ctx_audit.property.name == "audit" && m.property.name == "log" {
                                    let msg = first_string_arg(call).ok_or_else(|| {
                                        err(call.span, "ctx.audit.log requires a string literal message")
                                    })?;
                                    return Ok(PushdownStmtIR::AuditLog { message: msg });
                                }
                            }
                        }
                        Err(err(call.span, "host/database call stays on QuickJS"))
                    }
                    _ => Err(err(call.span, "statement stays on QuickJS")),
                }
            }
            _ => Err(err(es.span, "expression stays on QuickJS")),
        },
        _ => Err(err(stmt.span(), "statement stays on QuickJS")),
    }
}

fn first_string_arg(call: &CallExpression<'_>) -> Option<String> {
    let e = call.arguments.first()?.as_expression()?;
    if let Expression::StringLiteral(s) = unwrap_ts(e) {
        Some(s.value.as_str().to_string())
    } else {
        None
    }
}

fn lower_pushdown_cond(expr: &Expression<'_>) -> Result<PushdownCondIR, String> {
    match unwrap_ts(expr) {
        Expression::LogicalExpression(le) => match le.operator {
            LogicalOperator::And => Ok(PushdownCondIR::And(vec![
                lower_pushdown_cond(&le.left)?,
                lower_pushdown_cond(&le.right)?,
            ])),
            LogicalOperator::Or => Ok(PushdownCondIR::Or(vec![
                lower_pushdown_cond(&le.left)?,
                lower_pushdown_cond(&le.right)?,
            ])),
            _ => Err("logical operator not supported in pushdown".to_string()),
        },
        Expression::BinaryExpression(be) => {
            let op = match be.operator {
                BinaryOperator::StrictEquality | BinaryOperator::Equality => PushdownCmpOp::Eq,
                BinaryOperator::StrictInequality | BinaryOperator::Inequality => PushdownCmpOp::Ne,
                BinaryOperator::LessThan => PushdownCmpOp::Lt,
                BinaryOperator::LessEqualThan => PushdownCmpOp::Lte,
                BinaryOperator::GreaterThan => PushdownCmpOp::Gt,
                BinaryOperator::GreaterEqualThan => PushdownCmpOp::Gte,
                _ => return Err("condition is not a comparison".to_string()),
            };
            let field = extract_rec_field(&be.left)
                .ok_or_else(|| "comparison left-hand side must be rec.<field>".to_string())?;
            let rhs = lower_pushdown_val(&be.right)?;
            Ok(PushdownCondIR::Compare { field, op, rhs })
        }
        _ => Err("if condition is not a single comparison".to_string()),
    }
}

fn extract_rec_field(expr: &Expression<'_>) -> Option<String> {
    match unwrap_ts(expr) {
        Expression::StaticMemberExpression(m) => {
            if let Expression::Identifier(obj) = unwrap_ts(&m.object) {
                if obj.name == "rec" || obj.name == "this" {
                    return Some(m.property.name.as_str().to_string());
                }
            }
            None
        }
        Expression::Identifier(id) => Some(id.name.as_str().to_string()),
        _ => None,
    }
}

fn lower_pushdown_val(expr: &Expression<'_>) -> Result<PushdownValueIR, String> {
    match unwrap_ts(expr) {
        Expression::NullLiteral(_) => Ok(PushdownValueIR::Null),
        Expression::BooleanLiteral(b) => Ok(PushdownValueIR::Bool(b.value)),
        Expression::NumericLiteral(n) => {
            let text = n.raw.as_ref().map(|r| r.as_str().to_string()).unwrap_or_else(|| n.value.to_string());
            if !n.value.is_finite() {
                return Err("non-finite numeric literal is not supported in pushdown".to_string());
            }
            Ok(PushdownValueIR::Numeric(text))
        }
        Expression::UnaryExpression(u) if matches!(u.operator, UnaryOperator::UnaryNegation) => {
            if let Expression::NumericLiteral(n) = unwrap_ts(&u.argument) {
                let text = n.raw.as_ref().map(|r| r.as_str().to_string()).unwrap_or_else(|| n.value.to_string());
                return Ok(PushdownValueIR::Numeric(format!("-{text}")));
            }
            Err("unary expression not supported in pushdown".to_string())
        }
        Expression::StringLiteral(s) => Ok(PushdownValueIR::Text(s.value.as_str().to_string())),
        Expression::StaticMemberExpression(m) => {
            if let Expression::Identifier(obj) = unwrap_ts(&m.object) {
                if obj.name == "rec" || obj.name == "this" {
                    return Ok(PushdownValueIR::Field(m.property.name.as_str().to_string()));
                }
            }
            Err("member access not translatable to pushdown".to_string())
        }
        Expression::Identifier(id) => {
            let name = id.name.as_str();
            if matches!(name, "NaN" | "Infinity" | "undefined") {
                return Err(format!("'{name}' is not supported in pushdown"));
            }
            Ok(PushdownValueIR::Field(name.to_string()))
        }
        _ => Err("value is not a literal or record field".to_string()),
    }
}

// ----------------------------------------------------
// UTF-8 BYTE-SAFE PRE-PASS & COORDINATE MAPPING
// ----------------------------------------------------

/// Replaces `150.50m` decimal literals outside comments, strings, templates, and regexes with `ctx.decimal("150.50")`.
fn preprocess_decimal_literals(raw: &str) -> (String, Vec<OffsetDelta>) {
    if !raw.contains('m') {
        return (raw.to_string(), Vec::new());
    }
    let bytes = raw.as_bytes();
    let mut out = String::with_capacity(raw.len() + 32);
    let mut deltas = Vec::new();
    let mut i = 0usize;
    let mut regex_ok = true;

    while i < bytes.len() {
        let b = bytes[i];
        // Line comment
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            let start = i;
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            out.push_str(&raw[start..i]);
            continue;
        }
        // Block comment
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            let start = i;
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            out.push_str(&raw[start..i]);
            continue;
        }
        // Quoted strings
        if b == b'"' || b == b'\'' {
            let start = i;
            i = skip_quoted(bytes, i, b);
            out.push_str(&raw[start..i]);
            regex_ok = false;
            continue;
        }
        // Template literal (tracks ${...} interpolation)
        if b == b'`' {
            let start = i;
            i = skip_template(bytes, i);
            out.push_str(&raw[start..i]);
            regex_ok = false;
            continue;
        }
        // Regex literal
        if b == b'/' && regex_ok {
            if let Some(end) = try_skip_regex(bytes, i) {
                out.push_str(&raw[i..end]);
                i = end;
                regex_ok = false;
                continue;
            }
        }
        // Decimal literal `<digits>[.<digits>]m`
        if b.is_ascii_digit() {
            let prev_is_ident = i > 0
                && (bytes[i - 1].is_ascii_alphanumeric()
                    || bytes[i - 1] == b'_'
                    || bytes[i - 1] == b'$'
                    || bytes[i - 1] == b'.');
            if !prev_is_ident {
                let start = i;
                let mut j = i;
                while j < bytes.len() && bytes[j].is_ascii_digit() {
                    j += 1;
                }
                if j + 1 < bytes.len() && bytes[j] == b'.' && bytes[j + 1].is_ascii_digit() {
                    j += 1;
                    while j < bytes.len() && bytes[j].is_ascii_digit() {
                        j += 1;
                    }
                }
                if j < bytes.len()
                    && bytes[j] == b'm'
                    && !bytes
                        .get(j + 1)
                        .is_some_and(|n| n.is_ascii_alphanumeric() || *n == b'_' || *n == b'$')
                {
                    let num = &raw[start..j];
                    let replacement = format!("ctx.decimal(\"{num}\")");
                    let pre_start = out.len();
                    out.push_str(&replacement);
                    let pre_end = out.len();
                    deltas.push(OffsetDelta {
                        pre_start,
                        pre_end,
                        orig_start: start,
                        orig_end: j + 1,
                    });
                    i = j + 1;
                    regex_ok = false;
                    continue;
                }
            }
        }

        if b < 0x80 {
            out.push(b as char);
            if !b.is_ascii_whitespace() {
                regex_ok = matches!(
                    b,
                    b'(' | b'[' | b'{' | b',' | b';' | b':' | b'=' | b'!' | b'?' | b'+' | b'-'
                        | b'*' | b'%' | b'&' | b'|' | b'^' | b'~' | b'<' | b'>'
                );
            }
            i += 1;
        } else {
            let ch = raw[i..].chars().next().unwrap_or(' ');
            out.push(ch);
            i += ch.len_utf8();
            regex_ok = false;
        }
    }

    (out, deltas)
}

fn skip_quoted(bytes: &[u8], start: usize, quote: u8) -> usize {
    let mut i = start + 1;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i += 2;
            continue;
        }
        if bytes[i] == quote {
            return i + 1;
        }
        i += 1;
    }
    bytes.len()
}

fn skip_template(bytes: &[u8], start: usize) -> usize {
    let mut i = start + 1;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i += 2;
            continue;
        }
        if bytes[i] == b'`' {
            return i + 1;
        }
        if bytes[i] == b'$' && bytes.get(i + 1) == Some(&b'{') {
            i += 2;
            let mut depth = 1usize;
            while i < bytes.len() && depth > 0 {
                match bytes[i] {
                    b'{' => {
                        depth += 1;
                        i += 1;
                    }
                    b'}' => {
                        depth -= 1;
                        i += 1;
                    }
                    b'"' | b'\'' => i = skip_quoted(bytes, i, bytes[i]),
                    b'`' => i = skip_template(bytes, i),
                    b'/' if bytes.get(i + 1) == Some(&b'/') => {
                        while i < bytes.len() && bytes[i] != b'\n' {
                            i += 1;
                        }
                    }
                    b'/' if bytes.get(i + 1) == Some(&b'*') => {
                        i += 2;
                        while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                            i += 1;
                        }
                        i = (i + 2).min(bytes.len());
                    }
                    _ => i += 1,
                }
            }
            continue;
        }
        i += 1;
    }
    bytes.len()
}

fn try_skip_regex(bytes: &[u8], start: usize) -> Option<usize> {
    let mut i = start + 1;
    let mut in_class = false;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\n' {
            return None;
        }
        i += 1;
        if b == b'\\' {
            if i < bytes.len() {
                i += 1;
            }
            continue;
        }
        if b == b'[' && !in_class {
            in_class = true;
            continue;
        }
        if b == b']' && in_class {
            in_class = false;
            continue;
        }
        if b == b'/' && !in_class {
            while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
                i += 1;
            }
            return Some(i);
        }
    }
    None
}

fn map_pre_to_orig(deltas: &[OffsetDelta], pre_off: usize) -> usize {
    let mut shift: isize = 0;
    for d in deltas {
        if pre_off < d.pre_start {
            break;
        }
        if pre_off <= d.pre_end {
            return d.orig_start;
        }
        shift += (d.orig_end as isize - d.orig_start as isize) - (d.pre_end as isize - d.pre_start as isize);
    }
    (pre_off as isize + shift).max(0) as usize
}

fn orig_offset_to_file_coords(
    raw: &str,
    body_line: u32,
    body_column: u32,
    byte_offset: usize,
) -> (usize, usize) {
    let clamped = byte_offset.min(raw.len());
    // Walk back to char boundary if ever inside a multi-byte char
    let mut safe_end = clamped;
    while safe_end > 0 && !raw.is_char_boundary(safe_end) {
        safe_end -= 1;
    }
    let prefix = &raw[..safe_end];
    let nl_count = prefix.bytes().filter(|&b| b == b'\n').count();
    let line = body_line.max(1) as usize + nl_count;
    let col = if nl_count == 0 {
        body_column.max(1) as usize + prefix.chars().count()
    } else {
        match prefix.rfind('\n') {
            Some(nl) => prefix[nl + 1..].chars().count() + 1,
            None => prefix.chars().count() + 1,
        }
    };
    (line, col)
}

fn scan_forbidden_ddl(
    raw: &str,
    body_line: u32,
    body_column: u32,
    diags: &mut Vec<CompilerDiagnosticIR>,
) {
    for (statement, start, end) in find_forbidden_ddl(raw) {
        let (line, column) = orig_offset_to_file_coords(raw, body_line, body_column, start);
        let width = raw[start..end].chars().count().max(1);
        diags.push(CompilerDiagnosticIR {
            severity: DiagnosticSeverity::Error,
            code: diag_codes::RAW_DDL_FORBIDDEN.to_string(),
            message: format!(
                "Destructive DDL (`{statement}`) is forbidden inside procedural BOS-Script triggers and codeunits."
            ),
            line,
            column,
            end_line: line,
            end_column: column + width,
            hint: Some("Use strongly typed `models.<Table>` repository methods or `ctx` APIs instead.".to_string()),
            ..Default::default()
        });
    }
}

/// Maximum number of words between `ALTER TABLE` and `DROP` that still count as one statement.
const ALTER_DROP_WINDOW: usize = 32;

/// Finds destructive DDL in script text: `DROP TABLE|SCHEMA|DATABASE|INDEX`, `TRUNCATE <name>` and
/// `ALTER TABLE ... DROP`. Matching is case-insensitive and treats any run of whitespace (including
/// newlines) as one space. Lines starting with `//` are skipped. Returns `(statement, start, end)` byte
/// ranges in `raw`.
pub(crate) fn find_forbidden_ddl(raw: &str) -> Vec<(String, usize, usize)> {
    let bytes = raw.as_bytes();
    let mut words: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    let mut line_start = true;
    while i < bytes.len() {
        let b = bytes[i];
        if line_start {
            let mut j = i;
            while j < bytes.len() && (bytes[j] == b' ' || bytes[j] == b'\t') {
                j += 1;
            }
            if bytes.get(j) == Some(&b'/') && bytes.get(j + 1) == Some(&b'/') {
                while j < bytes.len() && bytes[j] != b'\n' {
                    j += 1;
                }
                i = j;
                continue;
            }
            line_start = false;
        }
        if b == b'\n' {
            line_start = true;
            i += 1;
            continue;
        }
        if b.is_ascii_alphanumeric() || b == b'_' || b == b'$' {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'$') {
                i += 1;
            }
            words.push((start, i));
            continue;
        }
        i += 1;
    }

    let word = |idx: usize| words.get(idx).map(|&(s, e)| &raw[s..e]);
    let adjacent = |a: usize, b: usize| {
        matches!((words.get(a), words.get(b)), (Some(&(_, ae)), Some(&(bs, _))) if raw[ae..bs].chars().all(char::is_whitespace))
    };

    let mut hits = Vec::new();
    for idx in 0..words.len() {
        let Some(w) = word(idx) else { continue };
        if w.eq_ignore_ascii_case("DROP") && adjacent(idx, idx + 1) {
            if let Some(obj) = word(idx + 1)
                && ["TABLE", "SCHEMA", "DATABASE", "INDEX"].iter().any(|k| obj.eq_ignore_ascii_case(k))
            {
                hits.push((format!("DROP {}", obj.to_ascii_uppercase()), words[idx].0, words[idx + 1].1));
            }
        } else if w.eq_ignore_ascii_case("TRUNCATE") && adjacent(idx, idx + 1) {
            hits.push(("TRUNCATE".to_string(), words[idx].0, words[idx + 1].1));
        } else if w.eq_ignore_ascii_case("ALTER")
            && adjacent(idx, idx + 1)
            && word(idx + 1).is_some_and(|t| t.eq_ignore_ascii_case("TABLE"))
        {
            let stmt_start = words[idx].0;
            for k in (idx + 2)..(idx + 2 + ALTER_DROP_WINDOW).min(words.len()) {
                if raw[stmt_start..words[k].0].contains(';') {
                    break;
                }
                if word(k).is_some_and(|d| d.eq_ignore_ascii_case("DROP")) {
                    hits.push(("ALTER TABLE ... DROP".to_string(), stmt_start, words[k].1));
                    break;
                }
            }
        }
    }
    hits
}

fn host_member_allowed(first: &str, second: &str) -> bool {
    const NESTED: &[(&str, &[&str])] = &[
        (
            "crypto",
            &[
                "sha256",
                "randomBytes",
                "argon2Hash",
                "argon2Verify",
                "hmacSha256",
                "uuid",
                "uuidv7",
                "randomUUID",
                "bcryptHash",
                "bcryptVerify",
                "passwordHash",
                "passwordVerify",
                "passwordNeedsRehash",
                "totpGenerateSecret",
                "totpVerify",
            ],
        ),
        (
            "request",
            &[
                "ipAddress",
                "userAgent",
                "origin",
                "requestId",
                "securityProfile",
                "trustedDeviceToken",
            ],
        ),
        (
            "user",
            &[
                "id",
                "userId",
                "tenantId",
                "companyId",
                "roles",
                "workDate",
                "email",
                "username",
            ],
        ),
        (
            "calendar",
            &[
                "addDays",
                "addMonths",
                "diffDays",
                "today",
                "now",
                "isWeekend",
                "startOfMonth",
                "endOfMonth",
            ],
        ),
        (
            "workflow",
            &[
                "submitForApproval",
                "approve",
                "reject",
                "transition",
                "canTransition",
                "currentState",
            ],
        ),
        ("stateMachine", &["transition", "canTransition", "currentState"]),
        ("jobQueue", &["enqueue", "schedule"]),
        ("numSeries", &["next", "peek"]),
        ("noseries", &["next", "peek"]),
        ("lock", &["advisory"]),
        ("sequence", &["next"]),
        ("str", &["pad", "truncate", "slugify", "titleCase"]),
        ("date", &["startOf", "endOf", "addDays", "diffDays", "businessDays"]),
        ("tax", &["gst", "tds"]),
        ("email", &["send", "sendTemplate", "validateAddress"]),
        ("dimension", &["getSetId", "resolve", "validate"]),
        (
            "decimal",
            &[
                "from", "add", "sub", "mul", "div", "round", "cmp", "eq", "gt", "gte", "lt", "lte",
            ],
        ),
        ("audit", &["log"]),
        ("events", &["publish", "emit", "enqueueOutbox"]),
        ("security", &["hasRole", "requireRole", "checkPermission"]),
        ("http", &["get", "post"]),
        ("wasm", &["invoke"]),
        ("sidecar", &["call"]),
        (
            "ui",
            &[
                "toast", "message", "notify", "success", "warning", "error", "info", "confirm",
                "openModal", "navigate", "setFieldVisible", "setFieldEditable", "getMessages",
                "getDirectives", "clearMessages",
            ],
        ),
    ];
    const TOP: &[&str] = &[
        "tenantId", "tenant_id", "companyId", "userId", "roles", "now", "today", "afterMinutes",
        "afterDays", "assert", "ok", "err", "log", "call", "decimal", "notify", "crypto",
        "isProduction", "environment", "audit", "events", "security", "http", "wasm", "sidecar",
        "ui", "message", "toast", "db", "user", "calendar", "workflow", "numSeries", "noseries",
        "sequence", "lock", "str", "date", "tax", "email", "dimension", "stateMachine",
        "jobQueue", "session", "env", "postLedger", "checkPermission", "dispatchInterface",
        "error", "amountInWords", "current", "dataItem", "page", "report", "request",
    ];
    if !TOP.contains(&first) {
        return false;
    }
    if second.is_empty() || matches!(first, "db" | "current" | "dataItem" | "page" | "report") {
        return true;
    }
    NESTED
        .iter()
        .find(|(name, _)| *name == first)
        .map(|(_, members)| members.contains(&second))
        .unwrap_or(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_decimal_operator_precedence_and_ignores_comments_and_locals() {
        let mut decs = HashSet::new();
        decs.insert("amount".to_string());
        decs.insert("qty".to_string());
        decs.insert("price".to_string());
        decs.insert("total".to_string());

        let src = r#"
            // don't divide this comment
            let total = 0;
            const localSum = total + 1;
            rec.total = rec.amount + rec.qty * rec.price;
        "#;
        let out = compile_script(src, &ScriptContext::plain(&decs)).javascript;
        assert!(out.contains("const localSum = total + 1;"), "local var must not be rewritten: {out}");
        assert!(
            out.contains("rec.total = ctx.decimal(rec.amount).add(ctx.decimal(rec.qty).mul(rec.price)).toString();"),
            "precedence must evaluate * before +: {out}"
        );
        assert!(out.contains("// don't divide this comment"), "comment must stay intact: {out}");
    }

    #[test]
    fn unicode_before_get_in_for_of_hoists_without_panic() {
        let empty = HashSet::new();
        let src = r#"
            const label = "₹1,000 — invoice";
            for (const line of lines) {
                const item = Item.get(line.itemNo);
                total += item.price;
            }
        "#;
        let res = compile_script(src, &ScriptContext::plain(&empty));
        assert!(res.javascript.contains("Item.getMany(__bosCollect(lines"), "{}", res.javascript);
        assert!(res.diagnostics.iter().any(|d| d.code == diag_codes::LOOP_GET_HOISTED));
    }

    #[test]
    fn typescript_erasure_and_line_preservation_and_coords() {
        let empty = HashSet::new();
        let ts = "interface Config { host: string; }\nconst msg: string = \"interface Fake { a: number }\";\nconst ok: boolean = true;\nctx.unknownNs.fail();\n";
        let ctx = ScriptContext {
            codeunit_name: Some("Demo"),
            body_line: 40,
            body_column: 10,
            ..ScriptContext::plain(&empty)
        };
        let res = compile_script(ts, &ctx);
        assert_eq!(ts.lines().count(), res.javascript.lines().count());
        assert!(res.javascript.contains("\"interface Fake { a: number }\""));
        assert!(res.javascript.contains("const ok"));
        let host_diag = res
            .diagnostics
            .iter()
            .find(|d| d.code == diag_codes::INVALID_HOST_MEMBER)
            .expect("host diag");
        assert_eq!(host_diag.line, 43);
        assert_eq!(host_diag.column, 1);
    }

    #[test]
    fn decimal_m_literals_lower_cleanly() {
        let src = r#"
            const price = 150.50m;
            const note = "100m sprint";
            const delay = 100ms;
        "#;
        let js = strip_typescript(src);
        assert!(js.contains(r#"const price = ctx.decimal("150.50");"#), "{js}");
        assert!(js.contains(r#""100m sprint""#), "{js}");
        assert!(js.contains("100ms"), "{js}");
    }

    #[test]
    fn ts_enums_using_assertions_and_mixed_decimal_warning() {
        let mut decs = HashSet::new();
        decs.insert("amount".to_string());

        let ts = r#"
            enum Status { Open = "Open", Released = "Released" }
            using tx = openTx();
            const { a }: { a: number } = obj;
            const s = (<string>rawVal)! as any;
            const total = rec.amount + fee;
        "#;
        let res = compile_script(ts, &ScriptContext::plain(&decs));
        assert!(res.javascript.contains("Object.freeze("), "{}", res.javascript);
        assert!(res.javascript.contains("Open: \"Open\""), "{}", res.javascript);
        assert!(res.javascript.contains("const tx = openTx();"), "{}", res.javascript);
        assert!(res.javascript.contains("const { a }"), "{}", res.javascript);
        assert!(!res.javascript.contains("as any"), "{}", res.javascript);
        assert!(!res.javascript.contains("<string>"), "{}", res.javascript);
        assert!(
            res.diagnostics.iter().any(|d| d.code == diag_codes::DECIMAL_MIXED_MATH),
            "expected BOS5010 warning for mixed rec.amount + fee: {:#?}",
            res.diagnostics
        );
    }

    #[test]
    fn opt_in_pushdown_ast_lowers_to_ir_and_rejects_unsupported() {
        let empty = HashSet::new();
        let src = r#"
            rec.testPositive("qty");
            if (rec.qty > 0) {
                rec.status = "Approved";
            }
            ctx.audit.log("checked");
        "#;
        let ctx = ScriptContext {
            codeunit_name: Some("BatchUpdate"),
            is_pushdown_opted_in: true,
            body_line: 1,
            body_column: 1,
            ..ScriptContext::plain(&empty)
        };
        let res = compile_script(src, &ctx);
        assert!(res.pushdown_eligible, "{:#?}", res.diagnostics);
        assert_eq!(res.pushdown_body.len(), 3);

        let bad = r#"
            for (const row of SalesLine) {
                row.total = 1;
            }
        "#;
        let bad_res = compile_script(bad, &ctx);
        assert!(!bad_res.pushdown_eligible);
        assert!(
            bad_res.diagnostics.iter().any(|d| d.code == diag_codes::PUSHDOWN_INELIGIBLE),
            "{:#?}",
            bad_res.diagnostics
        );
    }
}
