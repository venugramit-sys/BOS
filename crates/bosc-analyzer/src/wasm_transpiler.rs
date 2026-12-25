use std::collections::HashMap;

use bosc_ir::{CodeunitIR, MethodIR};
use oxc_allocator::Allocator;
use oxc_ast::ast::{
    AssignmentOperator, AssignmentTarget, BinaryOperator, BindingPattern, CallExpression,
    Expression, ForStatementInit, LogicalOperator, Statement, UnaryOperator, UpdateOperator,
};
use oxc_parser::Parser;
use oxc_span::SourceType;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WasmTy {
    I32,
    I64,
    F32,
    F64,
}

impl WasmTy {
    fn as_wat(self) -> &'static str {
        match self {
            WasmTy::I32 => "i32",
            WasmTy::I64 => "i64",
            WasmTy::F32 => "f32",
            WasmTy::F64 => "f64",
        }
    }

    fn is_float(self) -> bool {
        matches!(self, WasmTy::F32 | WasmTy::F64)
    }

    fn is_int(self) -> bool {
        matches!(self, WasmTy::I32 | WasmTy::I64)
    }
}

/// Maps a BOS numeric primitive type to its WebAssembly value type.
///
/// Rejects `Decimal`, `String`, `Code`, records, and other non-primitive types so `Decimal` values
/// are never silently downgraded to binary `f64`.
pub fn bos_type_to_wasm_type(bos_type: &str) -> Result<&'static str, String> {
    match bos_type.trim().to_ascii_lowercase().as_str() {
        "i32" | "int" | "integer" | "boolean" | "bool" => Ok("i32"),
        "i64" | "bigint" | "long" => Ok("i64"),
        "f32" | "float" => Ok("f32"),
        "f64" | "number" | "double" => Ok("f64"),
        other => Err(format!(
            "@wasm only supports i32, i64, f32, or f64 parameters/returns; '{other}' cannot be lowered without losing exact semantics"
        )),
    }
}

fn parse_wasm_ty(bos_type: &str) -> Result<WasmTy, String> {
    match bos_type_to_wasm_type(bos_type)? {
        "i32" => Ok(WasmTy::I32),
        "i64" => Ok(WasmTy::I64),
        "f32" => Ok(WasmTy::F32),
        "f64" => Ok(WasmTy::F64),
        _ => unreachable!(),
    }
}

/// Returns `true` only for methods explicitly opted into WebAssembly via `@wasm`.
pub fn can_transpile_to_wasm(method: &MethodIR) -> bool {
    method.is_wasm || method.annotations.iter().any(|a| a == "wasm")
}

/// Compile a pre-parsed Oxc function body directly into a WAT `(func ...)` block so
/// callers inside `script_pipeline` do not pay a second `oxc_parser` parse.
pub(crate) fn transpile_oxc_function_to_wat(
    method_name: &str,
    params: &[(String, String)],
    return_type: Option<&str>,
    stmts: &[Statement<'_>],
) -> Result<String, String> {
    let ret_ty = match return_type.map(str::trim).filter(|s| !s.is_empty()) {
        Some(rt) => parse_wasm_ty(rt)?,
        None => WasmTy::F64,
    };

    let mut compiler = WasmCompiler {
        vars: HashMap::new(),
        declared_locals: Vec::new(),
        ret_ty,
        loop_counter: 0,
    };

    let mut param_defs = Vec::with_capacity(params.len());
    for (p_name, p_type) in params {
        let clean_name = clean_var_name(p_name);
        let wasm_ty = parse_wasm_ty(p_type)?;
        compiler.vars.insert(clean_name.clone(), wasm_ty);
        param_defs.push(format!("(param ${clean_name} {})", wasm_ty.as_wat()));
    }

    let mut wat_body = compiler.compile_stmt_list(stmts)?;
    if wat_body.is_empty() {
        wat_body.push(format!("    {}", const_wat(ret_ty, 0.0)));
    }

    let params_str = if param_defs.is_empty() {
        String::new()
    } else {
        format!(" {}", param_defs.join(" "))
    };

    let locals_str = if compiler.declared_locals.is_empty() {
        String::new()
    } else {
        let list: Vec<String> = compiler
            .declared_locals
            .iter()
            .map(|(l, ty)| format!("(local ${l} {})", ty.as_wat()))
            .collect();
        format!("\n    {}", list.join(" "))
    };

    let func_name = clean_var_name(method_name);
    Ok(format!(
        "  (func ${func_name} (export \"{orig}\"){params_str} (result {ret}){locals_str}\n{body}\n  )",
        orig = method_name,
        ret = ret_ty.as_wat(),
        body = wat_body.join("\n"),
    ))
}

/// Transpiles an `@wasm`-annotated method into a WebAssembly Text (`WAT`) function.
pub fn transpile_method_to_wat(method: &MethodIR) -> Result<String, String> {
    if !can_transpile_to_wasm(method) {
        return Err(format!(
            "Method '{}' is not marked @wasm; unannotated methods run on QuickJS",
            method.name
        ));
    }

    let script = method.script.as_deref().unwrap_or("").trim();
    if script.is_empty() {
        return Err("Method has no script body".to_string());
    }

    let wrapped = format!("function __bos_wasm() {{\n{script}\n}}");
    let alloc = Allocator::default();
    let parsed = Parser::new(&alloc, &wrapped, SourceType::script().with_typescript(true)).parse();
    if let Some(diag) = parsed.diagnostics.first() {
        return Err(format!("Syntax error in @wasm method '{}': {diag}", method.name));
    }

    let Some(Statement::FunctionDeclaration(func)) = parsed.program.body.first() else {
        return Err("Internal @wasm parser wrapper failure".to_string());
    };
    let body = func.body.as_ref().ok_or("Missing @wasm function body")?;

    transpile_oxc_function_to_wat(
        &method.name,
        &method.params,
        method.return_type.as_deref(),
        &body.statements,
    )
}

/// Transpiles all opted-in `@wasm` methods in a `CodeunitIR` into a WebAssembly Text module,
/// reusing pre-compiled `MethodIR.wasm_bytes` when cached during semantic lowering.
pub fn transpile_codeunit_to_wasm(cu: &CodeunitIR) -> Result<Vec<u8>, String> {
    let mut funcs = Vec::new();
    for m in &cu.methods {
        if cu.is_wasm || can_transpile_to_wasm(m) {
            if let Some(cached) = m.wasm_bytes.as_ref().filter(|b| !b.is_empty()) {
                if let Ok(wat_func) = std::str::from_utf8(cached) {
                    funcs.push(wat_func.to_string());
                    continue;
                }
            }
            let mut m_owned;
            let method_ref = if cu.is_wasm && !m.is_wasm {
                m_owned = m.clone();
                m_owned.is_wasm = true;
                &m_owned
            } else {
                m
            };
            funcs.push(
                transpile_method_to_wat(method_ref)
                    .map_err(|e| format!("Failed to compile method '{}' on '{}' to @wasm: {e}", m.name, cu.name))?,
            );
        }
    }

    if funcs.is_empty() {
        return Err(format!("Codeunit '{}' has no @wasm methods", cu.name));
    }

    Ok(format!("(module\n{}\n)", funcs.join("\n\n")).into_bytes())
}

struct WasmCompiler {
    vars: HashMap<String, WasmTy>,
    declared_locals: Vec<(String, WasmTy)>,
    ret_ty: WasmTy,
    loop_counter: usize,
}

impl WasmCompiler {
    fn declare_local(&mut self, name: &str, ty: WasmTy) -> Result<(), String> {
        if let Some(&existing) = self.vars.get(name) {
            if existing != ty {
                return Err(format!(
                    "Variable '${name}' redeclared with incompatible WASM type ({} vs {})",
                    ty.as_wat(),
                    existing.as_wat()
                ));
            }
            return Ok(());
        }
        self.vars.insert(name.to_string(), ty);
        self.declared_locals.push((name.to_string(), ty));
        Ok(())
    }

    fn compile_stmt_list(&mut self, stmts: &[Statement<'_>]) -> Result<Vec<String>, String> {
        let mut out = Vec::new();
        for stmt in stmts {
            self.compile_stmt(stmt, &mut out)?;
        }
        Ok(out)
    }

    fn compile_stmt(&mut self, stmt: &Statement<'_>, out: &mut Vec<String>) -> Result<(), String> {
        match stmt {
            Statement::EmptyStatement(_) => Ok(()),
            Statement::BlockStatement(bs) => {
                for s in &bs.body {
                    self.compile_stmt(s, out)?;
                }
                Ok(())
            }
            Statement::VariableDeclaration(vd) => self.compile_var_decl(vd, out),
            Statement::ReturnStatement(rs) => {
                let expr = rs
                    .argument
                    .as_ref()
                    .ok_or("@wasm return statement requires a numeric expression")?;
                let (wat, actual) = self.compile_expr(expr, self.ret_ty)?;
                out.extend(wat);
                if actual != self.ret_ty {
                    emit_cast(out, actual, self.ret_ty)?;
                }
                out.push("    return".to_string());
                Ok(())
            }
            Statement::IfStatement(ifs) => self.compile_if(ifs, out),
            Statement::WhileStatement(ws) => {
                let (cond_wat, cond_ty) = self.compile_expr(&ws.test, WasmTy::I32)?;
                if cond_ty != WasmTy::I32 {
                    return Err("while condition in @wasm must evaluate to boolean/i32".to_string());
                }
                self.loop_counter += 1;
                let b_label = format!("$B_{}", self.loop_counter);
                let l_label = format!("$L_{}", self.loop_counter);
                out.push(format!("    (block {b_label}"));
                out.push(format!("      (loop {l_label}"));
                for line in cond_wat {
                    out.push(format!("    {line}"));
                }
                out.push("        i32.eqz".to_string());
                out.push(format!("        br_if {b_label}"));
                let mut body_wat = Vec::new();
                self.compile_stmt(&ws.body, &mut body_wat)?;
                for line in body_wat {
                    out.push(format!("    {line}"));
                }
                out.push(format!("        br {l_label}"));
                out.push("      )".to_string());
                out.push("    )".to_string());
                Ok(())
            }
            Statement::ForStatement(fs) => {
                if let Some(init) = &fs.init {
                    match init {
                        ForStatementInit::VariableDeclaration(vd) => {
                            self.compile_var_decl(vd, out)?;
                        }
                        _ => {
                            let Some(expr) = init.as_expression() else {
                                return Err("Unsupported for-loop initializer in @wasm".to_string());
                            };
                            self.compile_step_expr(expr, out)?;
                        }
                    }
                }
                self.loop_counter += 1;
                let b_label = format!("$B_{}", self.loop_counter);
                let l_label = format!("$L_{}", self.loop_counter);
                out.push(format!("    (block {b_label}"));
                out.push(format!("      (loop {l_label}"));
                if let Some(test) = &fs.test {
                    let (cond_wat, cond_ty) = self.compile_expr(test, WasmTy::I32)?;
                    if cond_ty != WasmTy::I32 {
                        return Err("for condition in @wasm must evaluate to boolean/i32".to_string());
                    }
                    for line in cond_wat {
                        out.push(format!("    {line}"));
                    }
                    out.push("        i32.eqz".to_string());
                    out.push(format!("        br_if {b_label}"));
                }
                let mut body_wat = Vec::new();
                self.compile_stmt(&fs.body, &mut body_wat)?;
                for line in body_wat {
                    out.push(format!("    {line}"));
                }
                if let Some(update) = &fs.update {
                    let mut upd_wat = Vec::new();
                    self.compile_step_expr(update, &mut upd_wat)?;
                    for line in upd_wat {
                        out.push(format!("    {line}"));
                    }
                }
                out.push(format!("        br {l_label}"));
                out.push("      )".to_string());
                out.push("    )".to_string());
                Ok(())
            }
            Statement::ExpressionStatement(es) => self.compile_step_expr(&es.expression, out),
            other => Err(format!(
                "Unsupported statement in @wasm ({:?}); strings, loops over collections, try/catch, and host calls are forbidden",
                std::mem::discriminant(other)
            )),
        }
    }

    fn compile_var_decl(
        &mut self,
        vd: &oxc_ast::ast::VariableDeclaration<'_>,
        out: &mut Vec<String>,
    ) -> Result<(), String> {
        for decl in &vd.declarations {
            let name = match &decl.id {
                BindingPattern::BindingIdentifier(id) => clean_var_name(id.name.as_str()),
                _ => return Err("Destructuring declarations are not supported in @wasm".to_string()),
            };
            let annotated = decl
                .type_annotation
                .as_ref()
                .and_then(|ta| self.ts_type_hint(&ta.type_annotation))
                .transpose()?;
            let init_expr = decl
                .init
                .as_ref()
                .ok_or_else(|| format!("Variable '{name}' in @wasm must be initialized"))?;
            let inferred = annotated.unwrap_or_else(|| self.infer_expr_ty(init_expr, self.ret_ty));
            self.declare_local(&name, inferred)?;
            let (wat, actual) = self.compile_expr(init_expr, inferred)?;
            out.extend(wat);
            if actual != inferred {
                emit_cast(out, actual, inferred)?;
            }
            out.push(format!("    local.set ${name}"));
        }
        Ok(())
    }

    fn compile_step_expr(&mut self, expr: &Expression<'_>, out: &mut Vec<String>) -> Result<(), String> {
        match unwrap_parens(expr) {
            Expression::AssignmentExpression(ae) => self.compile_assignment(ae, out),
            Expression::UpdateExpression(ue) => self.compile_update(ue, out),
            other => Err(format!(
                "Unsupported standalone expression statement in @wasm ({:?})",
                std::mem::discriminant(other)
            )),
        }
    }

    fn compile_if(&mut self, ifs: &oxc_ast::ast::IfStatement<'_>, out: &mut Vec<String>) -> Result<(), String> {
        let (cond_wat, cond_ty) = self.compile_expr(&ifs.test, WasmTy::I32)?;
        if cond_ty != WasmTy::I32 {
            return Err("if condition in @wasm must evaluate to boolean/i32".to_string());
        }

        // Fast-path value if: `if (c) { return a; } else { return b; }` -> `(if (result <ret>) ...)`
        if let (Some(then_expr), Some(else_stmt)) = (single_return_expr(&ifs.consequent), ifs.alternate.as_ref()) {
            if let Some(else_expr) = single_return_expr(else_stmt) {
                out.extend(cond_wat);
                let (t_wat, t_ty) = self.compile_expr(then_expr, self.ret_ty)?;
                let (e_wat, e_ty) = self.compile_expr(else_expr, self.ret_ty)?;
                out.push(format!("    (if (result {})", self.ret_ty.as_wat()));
                out.push("      (then".to_string());
                for line in t_wat {
                    out.push(format!("    {line}"));
                }
                if t_ty != self.ret_ty {
                    emit_cast(out, t_ty, self.ret_ty)?;
                }
                out.push("      )".to_string());
                out.push("      (else".to_string());
                for line in e_wat {
                    out.push(format!("    {line}"));
                }
                if e_ty != self.ret_ty {
                    emit_cast(out, e_ty, self.ret_ty)?;
                }
                out.push("      )".to_string());
                out.push("    )".to_string());
                out.push("    return".to_string());
                return Ok(());
            }
        }

        out.extend(cond_wat);
        out.push("    (if".to_string());
        out.push("      (then".to_string());
        let mut then_wat = Vec::new();
        self.compile_stmt(&ifs.consequent, &mut then_wat)?;
        for line in then_wat {
            out.push(format!("    {line}"));
        }
        out.push("      )".to_string());
        if let Some(alt) = &ifs.alternate {
            out.push("      (else".to_string());
            let mut alt_wat = Vec::new();
            self.compile_stmt(alt, &mut alt_wat)?;
            for line in alt_wat {
                out.push(format!("    {line}"));
            }
            out.push("      )".to_string());
        }
        out.push("    )".to_string());
        Ok(())
    }

    fn compile_assignment(
        &mut self,
        ae: &oxc_ast::ast::AssignmentExpression<'_>,
        out: &mut Vec<String>,
    ) -> Result<(), String> {
        let name = match &ae.left {
            AssignmentTarget::AssignmentTargetIdentifier(id) => clean_var_name(id.name.as_str()),
            _ => return Err("Only local scalar variable assignments are allowed in @wasm".to_string()),
        };
        let target_ty = *self
            .vars
            .get(&name)
            .ok_or_else(|| format!("Assignment to undeclared variable '{name}' in @wasm"))?;

        match ae.operator {
            AssignmentOperator::Assign => {
                let (wat, actual) = self.compile_expr(&ae.right, target_ty)?;
                out.extend(wat);
                if actual != target_ty {
                    emit_cast(out, actual, target_ty)?;
                }
                out.push(format!("    local.set ${name}"));
                Ok(())
            }
            AssignmentOperator::Addition
            | AssignmentOperator::Subtraction
            | AssignmentOperator::Multiplication
            | AssignmentOperator::Division => {
                out.push(format!("    local.get ${name}"));
                let (wat, actual) = self.compile_expr(&ae.right, target_ty)?;
                out.extend(wat);
                if actual != target_ty {
                    emit_cast(out, actual, target_ty)?;
                }
                let op = match ae.operator {
                    AssignmentOperator::Addition => "add",
                    AssignmentOperator::Subtraction => "sub",
                    AssignmentOperator::Multiplication => "mul",
                    AssignmentOperator::Division if target_ty.is_float() => "div",
                    AssignmentOperator::Division => "div_s",
                    _ => unreachable!(),
                };
                out.push(format!("    {}.{op}", target_ty.as_wat()));
                out.push(format!("    local.set ${name}"));
                Ok(())
            }
            other => Err(format!("Unsupported assignment operator {other:?} in @wasm")),
        }
    }

    fn compile_update(
        &mut self,
        ue: &oxc_ast::ast::UpdateExpression<'_>,
        out: &mut Vec<String>,
    ) -> Result<(), String> {
        let name = match &ue.argument {
            oxc_ast::ast::SimpleAssignmentTarget::AssignmentTargetIdentifier(id) => {
                clean_var_name(id.name.as_str())
            }
            _ => return Err("Increment/decrement in @wasm only supports local variables".to_string()),
        };
        let target_ty = *self
            .vars
            .get(&name)
            .ok_or_else(|| format!("Update of undeclared variable '{name}' in @wasm"))?;
        out.push(format!("    local.get ${name}"));
        out.push(format!("    {}", const_wat(target_ty, 1.0)));
        let op = match ue.operator {
            UpdateOperator::Increment => "add",
            UpdateOperator::Decrement => "sub",
        };
        out.push(format!("    {}.{op}", target_ty.as_wat()));
        out.push(format!("    local.set ${name}"));
        Ok(())
    }

    fn compile_expr(&self, expr: &Expression<'_>, hint: WasmTy) -> Result<(Vec<String>, WasmTy), String> {
        match expr {
            Expression::ParenthesizedExpression(pe) => self.compile_expr(&pe.expression, hint),
            Expression::TSAsExpression(e) => {
                let target = self.ts_type_hint(&e.type_annotation).transpose()?.unwrap_or(hint);
                let (mut wat, actual) = self.compile_expr(&e.expression, target)?;
                if actual != target {
                    emit_cast(&mut wat, actual, target)?;
                }
                Ok((wat, target))
            }
            Expression::TSTypeAssertion(e) => {
                let target = self.ts_type_hint(&e.type_annotation).transpose()?.unwrap_or(hint);
                let (mut wat, actual) = self.compile_expr(&e.expression, target)?;
                if actual != target {
                    emit_cast(&mut wat, actual, target)?;
                }
                Ok((wat, target))
            }
            Expression::TSNonNullExpression(e) => self.compile_expr(&e.expression, hint),
            Expression::TSSatisfiesExpression(e) => self.compile_expr(&e.expression, hint),
            Expression::NumericLiteral(n) => {
                let is_int_lit = n
                    .raw
                    .as_deref()
                    .map(|r| !r.contains('.') && !r.contains('e') && !r.contains('E'))
                    .unwrap_or(false);
                let ty = if is_int_lit && hint.is_int() {
                    hint
                } else if hint == WasmTy::F32 {
                    WasmTy::F32
                } else {
                    WasmTy::F64
                };
                Ok((vec![format!("    {}", const_wat(ty, n.value))], ty))
            }
            Expression::BooleanLiteral(b) => Ok((
                vec![format!("    i32.const {}", if b.value { 1 } else { 0 })],
                WasmTy::I32,
            )),
            Expression::Identifier(id) => {
                let name = clean_var_name(id.name.as_str());
                if name == "ctx" || name == "rec" || name == "xRec" {
                    return Err(format!(
                        "Host/database identifier '{name}' is forbidden inside @wasm kernels"
                    ));
                }
                let &ty = self
                    .vars
                    .get(&name)
                    .ok_or_else(|| format!("Unknown variable '{name}' in @wasm expression"))?;
                Ok((vec![format!("    local.get ${name}")], ty))
            }
            Expression::UnaryExpression(ue) => match ue.operator {
                UnaryOperator::UnaryNegation => {
                    let (mut wat, ty) = self.compile_expr(&ue.argument, hint)?;
                    match ty {
                        WasmTy::F32 | WasmTy::F64 => wat.push(format!("    {}.neg", ty.as_wat())),
                        WasmTy::I32 | WasmTy::I64 => {
                            let mut neg_wat = vec![format!("    {}", const_wat(ty, 0.0))];
                            neg_wat.extend(wat);
                            neg_wat.push(format!("    {}.sub", ty.as_wat()));
                            wat = neg_wat;
                        }
                    }
                    Ok((wat, ty))
                }
                UnaryOperator::UnaryPlus => self.compile_expr(&ue.argument, hint),
                UnaryOperator::LogicalNot => {
                    let (mut wat, ty) = self.compile_expr(&ue.argument, WasmTy::I32)?;
                    if ty != WasmTy::I32 {
                        return Err("Logical '!' in @wasm requires an i32/boolean operand".to_string());
                    }
                    wat.push("    i32.eqz".to_string());
                    Ok((wat, WasmTy::I32))
                }
                other => Err(format!("Unsupported unary operator {other:?} in @wasm")),
            },
            Expression::BinaryExpression(be) => {
                let lhs_ty_hint = self.infer_expr_ty(&be.left, hint);
                let rhs_ty_hint = self.infer_expr_ty(&be.right, lhs_ty_hint);
                let common_ty = promote_ty(lhs_ty_hint, rhs_ty_hint);
                let (mut wat, l_actual) = self.compile_expr(&be.left, common_ty)?;
                if l_actual != common_ty {
                    emit_cast(&mut wat, l_actual, common_ty)?;
                }
                let (mut r_wat, r_actual) = self.compile_expr(&be.right, common_ty)?;
                if r_actual != common_ty {
                    emit_cast(&mut r_wat, r_actual, common_ty)?;
                }
                wat.extend(r_wat);

                let (op, out_ty) = match be.operator {
                    BinaryOperator::Addition => ("add", common_ty),
                    BinaryOperator::Subtraction => ("sub", common_ty),
                    BinaryOperator::Multiplication => ("mul", common_ty),
                    BinaryOperator::Division => (if common_ty.is_float() { "div" } else { "div_s" }, common_ty),
                    BinaryOperator::Remainder => {
                        if !common_ty.is_int() {
                            return Err("Remainder '%' in @wasm is only supported for i32/i64".to_string());
                        }
                        ("rem_s", common_ty)
                    }
                    BinaryOperator::LessThan => (if common_ty.is_float() { "lt" } else { "lt_s" }, WasmTy::I32),
                    BinaryOperator::LessEqualThan => (if common_ty.is_float() { "le" } else { "le_s" }, WasmTy::I32),
                    BinaryOperator::GreaterThan => (if common_ty.is_float() { "gt" } else { "gt_s" }, WasmTy::I32),
                    BinaryOperator::GreaterEqualThan => (if common_ty.is_float() { "ge" } else { "ge_s" }, WasmTy::I32),
                    BinaryOperator::Equality | BinaryOperator::StrictEquality => ("eq", WasmTy::I32),
                    BinaryOperator::Inequality | BinaryOperator::StrictInequality => ("ne", WasmTy::I32),
                    other => return Err(format!("Unsupported binary operator {other:?} in @wasm")),
                };
                wat.push(format!("    {}.{op}", common_ty.as_wat()));
                Ok((wat, out_ty))
            }
            Expression::LogicalExpression(le) => {
                let (l_wat, l_ty) = self.compile_expr(&le.left, WasmTy::I32)?;
                let (r_wat, r_ty) = self.compile_expr(&le.right, WasmTy::I32)?;
                if l_ty != WasmTy::I32 || r_ty != WasmTy::I32 {
                    return Err("Logical &&/|| operands in @wasm must be boolean/i32".to_string());
                }
                let mut wat = l_wat;
                wat.push("    (if (result i32)".to_string());
                match le.operator {
                    LogicalOperator::And => {
                        wat.push("      (then".to_string());
                        for l in r_wat {
                            wat.push(format!("    {l}"));
                        }
                        wat.push("      )".to_string());
                        wat.push("      (else i32.const 0)".to_string());
                    }
                    LogicalOperator::Or => {
                        wat.push("      (then i32.const 1)".to_string());
                        wat.push("      (else".to_string());
                        for l in r_wat {
                            wat.push(format!("    {l}"));
                        }
                        wat.push("      )".to_string());
                    }
                    other => return Err(format!("Unsupported logical operator {other:?} in @wasm")),
                }
                wat.push("    )".to_string());
                Ok((wat, WasmTy::I32))
            }
            Expression::CallExpression(call) => self.compile_math_call(call, hint),
            Expression::StaticMemberExpression(_) | Expression::ComputedMemberExpression(_) => {
                Err("Member property reads (e.g. rec.*, ctx.*) are forbidden in @wasm".to_string())
            }
            Expression::ThisExpression(_) => {
                Err("'this' is forbidden inside @wasm kernels".to_string())
            }
            Expression::StringLiteral(_) | Expression::TemplateLiteral(_) => {
                Err("Strings are forbidden inside @wasm numeric kernels".to_string())
            }
            Expression::ObjectExpression(_) | Expression::ArrayExpression(_) => {
                Err("Objects and arrays are forbidden inside @wasm numeric kernels".to_string())
            }
            Expression::AwaitExpression(_) => {
                Err("Async 'await' operations are forbidden inside @wasm kernels".to_string())
            }
            other => Err(format!(
                "Unsupported expression in @wasm ({:?})",
                std::mem::discriminant(other)
            )),
        }
    }

    fn compile_math_call(&self, call: &CallExpression<'_>, hint: WasmTy) -> Result<(Vec<String>, WasmTy), String> {
        let Expression::StaticMemberExpression(m) = unwrap_parens(&call.callee) else {
            return Err("Only pure Math.* intrinsics may be called inside @wasm kernels".to_string());
        };
        let Expression::Identifier(root) = unwrap_parens(&m.object) else {
            return Err("Only Math.* intrinsics may be called inside @wasm kernels".to_string());
        };
        if root.name != "Math" {
            return Err(format!(
                "Host/function call '{}.{}' is forbidden inside @wasm kernels",
                root.name, m.property.name
            ));
        }

        let func = m.property.name.as_str();
        let float_ty = if hint == WasmTy::F32 { WasmTy::F32 } else { WasmTy::F64 };
        match func {
            "round" | "floor" | "ceil" | "abs" | "sqrt" => {
                let arg = call
                    .arguments
                    .first()
                    .and_then(|a| a.as_expression())
                    .ok_or_else(|| format!("Math.{func} requires 1 numeric argument"))?;
                if call.arguments.len() != 1 {
                    return Err(format!("Math.{func} expects 1 argument"));
                }
                let (mut wat, actual) = self.compile_expr(arg, float_ty)?;
                let target = if actual.is_float() { actual } else { float_ty };
                if actual != target {
                    emit_cast(&mut wat, actual, target)?;
                }
                let wasm_op = match func {
                    "round" => "nearest",
                    "floor" => "floor",
                    "ceil" => "ceil",
                    "abs" => "abs",
                    "sqrt" => "sqrt",
                    _ => unreachable!(),
                };
                wat.push(format!("    {}.{wasm_op}", target.as_wat()));
                Ok((wat, target))
            }
            "min" | "max" => {
                if call.arguments.len() != 2 {
                    return Err(format!("Math.{func} expects 2 arguments"));
                }
                let a = call.arguments[0].as_expression().ok_or("Spread arguments not allowed in @wasm")?;
                let b = call.arguments[1].as_expression().ok_or("Spread arguments not allowed in @wasm")?;
                let (mut wat, t1) = self.compile_expr(a, float_ty)?;
                let target = if t1.is_float() { t1 } else { float_ty };
                if t1 != target {
                    emit_cast(&mut wat, t1, target)?;
                }
                let (mut b_wat, t2) = self.compile_expr(b, target)?;
                if t2 != target {
                    emit_cast(&mut b_wat, t2, target)?;
                }
                wat.extend(b_wat);
                wat.push(format!("    {}.{func}", target.as_wat()));
                Ok((wat, target))
            }
            _ => Err(format!("Unsupported Math intrinsic 'Math.{func}' in @wasm")),
        }
    }

    fn infer_expr_ty(&self, expr: &Expression<'_>, fallback: WasmTy) -> WasmTy {
        match unwrap_parens(expr) {
            Expression::Identifier(id) => self.vars.get(&clean_var_name(id.name.as_str())).copied().unwrap_or(fallback),
            Expression::BooleanLiteral(_) => WasmTy::I32,
            Expression::NumericLiteral(n) => {
                let is_int = n
                    .raw
                    .as_deref()
                    .map(|r| !r.contains('.') && !r.contains('e') && !r.contains('E'))
                    .unwrap_or(false);
                if is_int && fallback.is_int() {
                    fallback
                } else {
                    WasmTy::F64
                }
            }
            Expression::BinaryExpression(be) => match be.operator {
                BinaryOperator::Equality
                | BinaryOperator::StrictEquality
                | BinaryOperator::Inequality
                | BinaryOperator::StrictInequality
                | BinaryOperator::LessThan
                | BinaryOperator::LessEqualThan
                | BinaryOperator::GreaterThan
                | BinaryOperator::GreaterEqualThan => WasmTy::I32,
                _ => {
                    let l = self.infer_expr_ty(&be.left, fallback);
                    let r = self.infer_expr_ty(&be.right, l);
                    promote_ty(l, r)
                }
            },
            Expression::LogicalExpression(_) => WasmTy::I32,
            Expression::TSAsExpression(e) => self
                .ts_type_hint(&e.type_annotation)
                .and_then(|r| r.ok())
                .unwrap_or_else(|| self.infer_expr_ty(&e.expression, fallback)),
            Expression::CallExpression(_) => WasmTy::F64,
            _ => fallback,
        }
    }

    fn ts_type_hint(&self, ts_ty: &oxc_ast::ast::TSType<'_>) -> Option<Result<WasmTy, String>> {
        match ts_ty {
            oxc_ast::ast::TSType::TSNumberKeyword(_) => Some(Ok(WasmTy::F64)),
            oxc_ast::ast::TSType::TSBooleanKeyword(_) => Some(Ok(WasmTy::I32)),
            oxc_ast::ast::TSType::TSBigIntKeyword(_) => Some(Ok(WasmTy::I64)),
            oxc_ast::ast::TSType::TSTypeReference(tr) => {
                let name = match &tr.type_name {
                    oxc_ast::ast::TSTypeName::IdentifierReference(id) => id.name.as_str(),
                    _ => return Some(Err("Unsupported qualified type in @wasm".to_string())),
                };
                Some(parse_wasm_ty(name))
            }
            oxc_ast::ast::TSType::TSStringKeyword(_) => {
                Some(Err("@wasm only supports i32, i64, f32, or f64; 'string' is forbidden".to_string()))
            }
            _ => Some(Err("Unsupported TypeScript type annotation in @wasm".to_string())),
        }
    }
}

fn clean_var_name(raw: &str) -> String {
    raw.trim().trim_start_matches('$').to_string()
}

fn unwrap_parens<'a, 'b>(mut expr: &'b Expression<'a>) -> &'b Expression<'a> {
    while let Expression::ParenthesizedExpression(pe) = expr {
        expr = &pe.expression;
    }
    expr
}

fn single_return_expr<'a, 'b>(stmt: &'b Statement<'a>) -> Option<&'b Expression<'a>> {
    match stmt {
        Statement::ReturnStatement(rs) => rs.argument.as_ref(),
        Statement::BlockStatement(bs) if bs.body.len() == 1 => match &bs.body[0] {
            Statement::ReturnStatement(rs) => rs.argument.as_ref(),
            _ => None,
        },
        _ => None,
    }
}

fn promote_ty(a: WasmTy, b: WasmTy) -> WasmTy {
    if a == b {
        return a;
    }
    match (a, b) {
        (WasmTy::F64, _) | (_, WasmTy::F64) => WasmTy::F64,
        (WasmTy::F32, _) | (_, WasmTy::F32) => WasmTy::F32,
        (WasmTy::I64, _) | (_, WasmTy::I64) => WasmTy::I64,
        _ => WasmTy::I32,
    }
}

fn const_wat(ty: WasmTy, val: f64) -> String {
    match ty {
        WasmTy::I32 => format!("i32.const {}", val as i32),
        WasmTy::I64 => format!("i64.const {}", val as i64),
        WasmTy::F32 => {
            if val.fract() == 0.0 {
                format!("f32.const {val:.1}")
            } else {
                format!("f32.const {val}")
            }
        }
        WasmTy::F64 => {
            if val.fract() == 0.0 {
                format!("f64.const {val:.1}")
            } else {
                format!("f64.const {val}")
            }
        }
    }
}

fn emit_cast(out: &mut Vec<String>, from: WasmTy, to: WasmTy) -> Result<(), String> {
    if from == to {
        return Ok(());
    }
    let op = match (from, to) {
        (WasmTy::I32, WasmTy::I64) => "i64.extend_i32_s",
        (WasmTy::I32, WasmTy::F32) => "f32.convert_i32_s",
        (WasmTy::I32, WasmTy::F64) => "f64.convert_i32_s",
        (WasmTy::I64, WasmTy::I32) => "i32.wrap_i64",
        (WasmTy::I64, WasmTy::F32) => "f32.convert_i64_s",
        (WasmTy::I64, WasmTy::F64) => "f64.convert_i64_s",
        (WasmTy::F32, WasmTy::F64) => "f64.promote_f32",
        (WasmTy::F64, WasmTy::F32) => "f32.demote_f64",
        (WasmTy::F64, WasmTy::I32) => "i32.trunc_f64_s",
        (WasmTy::F64, WasmTy::I64) => "i64.trunc_f64_s",
        (WasmTy::F32, WasmTy::I32) => "i32.trunc_f32_s",
        (WasmTy::F32, WasmTy::I64) => "i64.trunc_f32_s",
        _ => return Err(format!("Cannot implicitly convert {} to {} in @wasm", from.as_wat(), to.as_wat())),
    };
    out.push(format!("    {op}"));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wasm_method(
        name: &str,
        params: Vec<(&str, &str)>,
        ret: &str,
        script: &str,
        is_wasm: bool,
    ) -> MethodIR {
        MethodIR {
            name: name.to_string(),
            is_public: true,
            is_static: true,
            params: params
                .into_iter()
                .map(|(n, t)| (n.to_string(), t.to_string()))
                .collect(),
            return_type: Some(ret.to_string()),
            trigger_event: None,
            annotations: if is_wasm { vec!["wasm".to_string()] } else { Vec::new() },
            actions: Vec::new(),
            script: Some(script.to_string()),
            is_pushdown: false,
            is_wasm,
            wasm_bytes: None,
            ..Default::default()
        }
    }

    #[test]
    fn unannotated_methods_are_never_auto_wasm() {
        let plain = wasm_method("Calc", vec![("a", "f64")], "f64", "return a * 2.0;", false);
        assert!(!can_transpile_to_wasm(&plain));
        assert!(transpile_method_to_wat(&plain).is_err());
    }

    #[test]
    fn test_transpile_simple_arithmetic_and_precedence() {
        let method = wasm_method(
            "CalculateScore",
            vec![("a", "f64"), ("b", "f64"), ("c", "f64")],
            "f64",
            "return a + b * c;",
            true,
        );

        let wat = transpile_method_to_wat(&method).expect("transpilation succeeds");
        assert!(wat.contains("func $CalculateScore"), "{wat}");
        let mul_idx = wat.find("f64.mul").expect("mul");
        let add_idx = wat.find("f64.add").expect("add");
        assert!(mul_idx < add_idx, "AST must evaluate b * c before + a: {wat}");
    }

    #[test]
    fn test_transpile_conditional_discount() {
        let method = wasm_method(
            "CalculateDiscount",
            vec![("amount", "f64")],
            "f64",
            "if (amount > 1000.0) { return amount * 0.9; } else { return amount; }",
            true,
        );

        let wat = transpile_method_to_wat(&method).expect("conditional transpilation succeeds");
        assert!(wat.contains("f64.gt"), "{wat}");
        assert!(wat.contains("(if (result f64)"), "{wat}");
    }

    #[test]
    fn test_transpile_math_intrinsics_and_i32_loop() {
        let math_m = wasm_method(
            "CalculateCompoundInterest",
            vec![("principal", "f64"), ("rate", "f64")],
            "f64",
            "let interest = (principal * rate) / 100.0; return Math.round(interest);",
            true,
        );
        let wat = transpile_method_to_wat(&math_m).expect("math transpilation succeeds");
        assert!(wat.contains("f64.nearest"), "{wat}");

        let loop_m = wasm_method(
            "SumToN",
            vec![("n", "i32")],
            "i32",
            "let i = 0; let sum = 0; while (i < n) { sum += i; i++; } return sum;",
            true,
        );
        let loop_wat = transpile_method_to_wat(&loop_m).expect("i32 loop succeeds");
        assert!(loop_wat.contains("i32.lt_s"), "{loop_wat}");
        assert!(loop_wat.contains("i32.add"), "{loop_wat}");

        let for_m = wasm_method(
            "SumFor",
            vec![("count", "i32")],
            "i32",
            "let total = 0; for (let i = 0; i < count; i++) { total += i; } return total;",
            true,
        );
        let for_wat = transpile_method_to_wat(&for_m).expect("i32 for-loop succeeds");
        assert!(for_wat.contains("block $B_1"), "{for_wat}");
        assert!(for_wat.contains("loop $L_1"), "{for_wat}");
        assert!(for_wat.contains("i32.lt_s"), "{for_wat}");
        assert!(for_wat.contains("i32.add"), "{for_wat}");
    }

    #[test]
    fn rejects_decimal_and_host_calls() {
        let decimal_m = wasm_method(
            "BadDecimal",
            vec![("amount", "Decimal")],
            "Decimal",
            "return amount * 2.0;",
            true,
        );
        assert!(transpile_method_to_wat(&decimal_m).is_err());

        let ctx_m = wasm_method(
            "BadHost",
            vec![("x", "f64")],
            "f64",
            "ctx.log(x); return x;",
            true,
        );
        assert!(transpile_method_to_wat(&ctx_m).is_err());
    }
}
