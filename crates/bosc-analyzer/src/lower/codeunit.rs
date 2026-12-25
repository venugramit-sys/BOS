use bosc_ir::*;
use bosc_syntax::ast::*;
use crate::{
    AnalyzerError, SemanticAnalyzer,
    script_pipeline::{compile_script, ScriptContext},
};
use super::{format_expr, to_snake_case};
use std::collections::{HashMap, HashSet};

impl SemanticAnalyzer {
    pub(super) fn lower_state(&self, s: &StateDef, initial_out: &mut Option<String>) -> StateIR {
        let mut caption = s.name.clone();
        let mut badge = "neutral".to_string();
        let mut timeout_hours = None;
        let mut escalate_to = None;
        let mut allow_modify = true;
        let mut allow_delete = true;

        for p in &s.properties {
            match p.name.as_str() {
                "caption" => {
                    if let Expr::StringLit(val) = &p.value {
                        caption = val.clone();
                    }
                }
                "badge" => {
                    if let Expr::StringLit(val) = &p.value {
                        badge = val.clone();
                    }
                }
                "initial" => {
                    if let Expr::BoolLit(true) = &p.value {
                        *initial_out = Some(s.name.clone());
                    }
                }
                "allowModify" | "allow_modify" => {
                    if let Expr::BoolLit(b) = &p.value {
                        allow_modify = *b;
                    }
                }
                "allowDelete" | "allow_delete" => {
                    if let Expr::BoolLit(b) = &p.value {
                        allow_delete = *b;
                    }
                }
                _ => {}
            }
        }

        if let Some(to) = &s.timeout {
            let parsed_hours = match &to.duration_expr {
                Expr::IntLit(n) => Some(*n as u32),
                Expr::StringLit(st) => {
                    let lower = st.to_lowercase();
                    if let Some(num_str) = lower.strip_suffix('h') {
                        num_str.trim().parse::<u32>().ok()
                    } else if let Some(num_str) = lower.strip_suffix('d') {
                        num_str.trim().parse::<u32>().ok().map(|d| d * 24)
                    } else if let Some(num_str) = lower.strip_suffix('m') {
                        num_str.trim().parse::<u32>().ok().map(|m| m.div_ceil(60))
                    } else {
                        st.trim().parse::<u32>().ok()
                    }
                }
                _ => None,
            };
            timeout_hours = parsed_hours.or(Some(48));
            escalate_to = to.escalate_to.clone();
        }

        StateIR {
            name: s.name.clone(),
            caption,
            badge,
            timeout_hours,
            escalate_to,
            allow_modify,
            allow_delete,
        }
    }

    pub(super) fn lower_transition_with_context(
        &self,
        tr: &TransitionDef,
        decimal_fields: &HashSet<String>,
        script_diags: &mut Vec<CompilerDiagnosticIR>,
    ) -> Result<TransitionIR, AnalyzerError> {
        let mut caption = tr.name.clone();
        let mut icon = "Activity".to_string();
        let mut required_roles = Vec::new();

        for p in &tr.properties {
            if p.name == "caption" {
                if let Expr::StringLit(val) = &p.value {
                    caption = val.clone();
                }
            } else if p.name == "icon" {
                if let Expr::StringLit(val) = &p.value {
                    icon = val.clone();
                }
            } else if p.name == "roles"
                && let Expr::ArrayLit(arr) = &p.value
            {
                for role_expr in arr {
                    if let Expr::StringLit(r) = role_expr {
                        required_roles.push(r.clone());
                    } else if let Expr::Ident(r) = role_expr {
                        required_roles.push(r.clone());
                    }
                }
            }
        }

        let mut params = Vec::new();
        for p in &tr.params {
            params.push(self.lower_field(p)?);
        }

        let guard_script = tr.guard.as_ref().and_then(|g| {
            g.raw_source.as_ref().map(|s| {
                let ctx = ScriptContext {
                    body_line: g.body_line,
                    body_column: g.body_column,
                    ..ScriptContext::plain(decimal_fields)
                };
                let compiled = compile_script(s, &ctx);
                script_diags.extend(compiled.diagnostics);
                compiled.javascript
            })
        });
        let on_transition_script = tr.on_transition.as_ref().and_then(|ot| {
            ot.raw_source.as_ref().map(|s| {
                let ctx = ScriptContext {
                    body_line: ot.body_line,
                    body_column: ot.body_column,
                    ..ScriptContext::plain(decimal_fields)
                };
                let compiled = compile_script(s, &ctx);
                script_diags.extend(compiled.diagnostics);
                compiled.javascript
            })
        });
        let mut approval_tiers = Vec::new();
        if let Some(matrix) = &tr.approval_matrix {
            for tier in matrix {
                approval_tiers.push(ApprovalTierIR {
                    name: tier.name.clone(),
                    condition: format_expr(&tier.condition),
                    roles: tier.roles.clone(),
                });
            }
        }

        Ok(TransitionIR {
            name: tr.name.clone(),
            caption,
            icon,
            from_states: tr.from_states.clone(),
            to_state: tr.to_state.clone(),
            required_roles,
            params,
            guard_script,
            on_transition_script,
            approval_tiers,
        })
    }

    pub(super) fn lower_state_machine_with_context(
        &self,
        sm: &StateMachineDef,
        table_decimals: &HashMap<String, HashSet<String>>,
        script_diags: &mut Vec<CompilerDiagnosticIR>,
    ) -> Result<StateMachineIR, AnalyzerError> {
        let mut initial_state = "Draft".to_string();
        for prop in &sm.properties {
            if (prop.name == "initial" || prop.name == "initialState")
                && let Expr::StringLit(s) = &prop.value
            {
                initial_state = s.clone();
            } else if (prop.name == "initial" || prop.name == "initialState")
                && let Expr::Ident(s) = &prop.value
            {
                initial_state = s.clone();
            }
        }

        let mut states = Vec::new();
        let mut detected_init = None;
        for s in &sm.states {
            states.push(self.lower_state(s, &mut detected_init));
        }
        if let Some(init_st) = detected_init {
            initial_state = init_st;
        }

        let empty = HashSet::new();
        let decs = table_decimals
            .get(&sm.target_table.to_ascii_lowercase())
            .unwrap_or(&empty);
        let mut transitions = Vec::new();
        for tr in &sm.transitions {
            transitions.push(self.lower_transition_with_context(tr, decs, script_diags)?);
        }

        Ok(StateMachineIR {
            name: sm.name.clone(),
            target_table: to_snake_case(&sm.target_table),
            status_field: to_snake_case(&sm.status_field),
            initial_state,
            states,
            transitions,
        })
    }

    pub fn lower_state_machine_extension(&self, sme: &StateMachineExtDef) -> Result<StateMachineExtensionIR, AnalyzerError> {
        let mut diags = Vec::new();
        self.lower_state_machine_extension_with_context(sme, &mut diags)
    }

    pub(super) fn lower_state_machine_extension_with_context(
        &self,
        sme: &StateMachineExtDef,
        script_diags: &mut Vec<CompilerDiagnosticIR>,
    ) -> Result<StateMachineExtensionIR, AnalyzerError> {
        let mut states = Vec::new();
        let mut unused_init = None;
        for s in &sme.states {
            states.push(self.lower_state(s, &mut unused_init));
        }
        let empty = HashSet::new();
        let mut transitions = Vec::new();
        for tr in &sme.transitions {
            transitions.push(self.lower_transition_with_context(tr, &empty, script_diags)?);
        }
        Ok(StateMachineExtensionIR {
            name: sme.name.clone(),
            package_name: self.package_name.clone(),
            target_state_machine: sme.target_state_machine.clone(),
            states,
            transitions,
        })
    }

    pub(super) fn lower_codeunit_with_context(
        &self,
        cu: &CodeunitDef,
        table_decimals: &HashMap<String, HashSet<String>>,
        script_diags: &mut Vec<CompilerDiagnosticIR>,
    ) -> Result<CodeunitIR, AnalyzerError> {
        let is_exposed = cu.annotations.iter().any(|a| a == "exposed");
        let is_cu_pushdown = cu.annotations.iter().any(|a| a == "pushdown" || a == "amdp");
        let is_cu_wasm = cu.annotations.iter().any(|a| a == "wasm");
        let is_transactional = true;
        let empty = HashSet::new();
        let decs = cu
            .bound_table
            .as_deref()
            .and_then(|tbl| table_decimals.get(&tbl.to_ascii_lowercase()))
            .unwrap_or(&empty);
        let mut methods = Vec::new();

        for m in &cu.methods {
            let params: Vec<(String, String)> = m
                .params
                .iter()
                .map(|p| (p.name.clone(), p.param_type.clone()))
                .collect();
            let opted_pushdown = is_cu_pushdown || m.annotations.iter().any(|a| a == "pushdown" || a == "amdp");
            let is_wasm = is_cu_wasm || m.annotations.iter().any(|a| a == "wasm");

            let (script, actions, is_method_pushdown, pushdown_body, wasm_bytes) =
                match m.body.raw_source.as_ref() {
                    Some(raw) => {
                        let ctx = ScriptContext {
                            codeunit_name: Some(&cu.name),
                            decimal_fields: decs,
                            table_decimal_catalog: Some(table_decimals),
                            is_pushdown_opted_in: opted_pushdown,
                            is_wasm_opted_in: is_wasm,
                            method_name: Some(&m.name),
                            params: &params,
                            return_type: m.return_type.as_deref(),
                            check_column_sql_name: None,
                            body_line: m.body.body_line,
                            body_column: m.body.body_column,
                        };
                        let compiled = compile_script(raw, &ctx);
                        script_diags.extend(compiled.diagnostics);
                        (
                            Some(compiled.javascript),
                            compiled.actions,
                            opted_pushdown && compiled.pushdown_eligible,
                            compiled.pushdown_body,
                            compiled.wasm_bytes,
                        )
                    }
                    None => (None, Vec::new(), false, Vec::new(), None),
                };

            let method_ir = MethodIR {
                name: m.name.clone(),
                is_public: m.is_public,
                is_static: m.is_static,
                params,
                return_type: m.return_type.clone(),
                trigger_event: None,
                annotations: m.annotations.clone(),
                actions,
                script,
                is_pushdown: is_method_pushdown,
                is_wasm,
                wasm_bytes,
                pushdown_body,
                source_file: None,
                body_line: m.body.body_line,
                span: SourceSpanIR::new(m.span.line, m.span.column, m.span.line, m.span.column + m.name.len() as u32),
            };
            methods.push(method_ir);
        }

        let any_pushdown = methods.iter().any(|m| m.is_pushdown);
        Ok(CodeunitIR {
            package_name: self.package_name.clone(),
            name: cu.name.clone(),
            bound_table: cu.bound_table.clone(),
            is_exposed,
            is_transactional,
            is_pushdown: is_cu_pushdown && any_pushdown,
            is_wasm: is_cu_wasm,
            wasm_bytes: None,
            execution_mode: if any_pushdown {
                Some(ExecutionModeIR::AmdpPushdown)
            } else if is_cu_wasm {
                Some(ExecutionModeIR::Wasm)
            } else {
                Some(ExecutionModeIR::BytecodeInterpreter)
            },
            max_fuel: Some(1_000_000),
            methods,
        })
    }

    pub(super) fn lower_interface(&self, iface: &InterfaceDef) -> Result<InterfaceIR, AnalyzerError> {
        let mut methods = Vec::new();
        for m in &iface.methods {
            let params = m.params.iter().map(|p| (p.name.clone(), p.param_type.clone())).collect();
            methods.push(MethodIR {
                name: m.name.clone(),
                is_public: true,
                is_static: false,
                params,
                return_type: m.return_type.clone(),
                trigger_event: None,
                annotations: Vec::new(),
                actions: Vec::new(),
                script: None,
                is_pushdown: false,
                is_wasm: false,
                wasm_bytes: None,
                pushdown_body: Vec::new(),
                source_file: None,
                body_line: m.span.line,
                span: SourceSpanIR::new(m.span.line, m.span.column, m.span.line, m.span.column + m.name.len() as u32),
            });
        }
        Ok(InterfaceIR {
            name: iface.name.clone(),
            methods,
        })
    }


}
