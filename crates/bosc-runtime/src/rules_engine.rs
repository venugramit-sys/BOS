//! Embedded Visual Decision Rules Engine powered by GoRules `zen-expression`.
//!
//! Evaluates high-speed business decision tables (pricing tiers, GST/VAT tax splits,
//! approval workflows, commission slabs) safely in pure Rust with microsecond latency,
//! bounded `moka` rule caching, and exact decimal arithmetic.

use moka::sync::Cache;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use zen_expression::variable::Variable;
use zen_expression::{evaluate_expression, evaluate_unary_expression};

use crate::RuntimeError;

/// Hard cap on rule rows per decision table evaluation (fairness under load).
pub const MAX_RULES_PER_TABLE: usize = 512;
/// Hard cap on Collect hit-policy result rows returned to the caller.
pub const MAX_COLLECT_RESULTS: usize = 256;
/// Hard cap on JSON context payload size for rules evaluation (bytes).
pub const MAX_RULES_CONTEXT_BYTES: usize = 64 * 1024;

/// Hit policy governing how matching rows in a decision table are returned.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum HitPolicy {
    /// Stop at the first matching rule row and return its evaluated outputs.
    #[default]
    First,
    /// Collect every matching rule row and return `{ "results": [...] }`.
    Collect,
}

/// Input column definition of a decision table.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DecisionInputColumn {
    /// Key identifier matching a row cell and (by default) an input JSON field.
    pub id: String,
    /// Optional ZEN expression evaluated against input context to produce `$` (defaults to `id`).
    #[serde(default)]
    pub field: Option<String>,
}

/// Output column definition of a decision table.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DecisionOutputColumn {
    /// Output JSON field key.
    pub id: String,
    /// Optional output field override.
    #[serde(default)]
    pub field: Option<String>,
}

/// Single rule row: `inputs` map col ID -> unary condition (empty / `""` matches any),
/// `outputs` map col ID -> expression or literal value.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DecisionRuleRow {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub inputs: std::collections::HashMap<String, String>,
    #[serde(default)]
    pub outputs: std::collections::HashMap<String, serde_json::Value>,
}

/// Declarative Decision Table artifact stored in catalog/cache and evaluated at microsecond speed.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DecisionTable {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub hit_policy: HitPolicy,
    #[serde(default)]
    pub inputs: Vec<DecisionInputColumn>,
    #[serde(default)]
    pub outputs: Vec<DecisionOutputColumn>,
    #[serde(default)]
    pub rules: Vec<DecisionRuleRow>,
}

/// High-throughput bounded decision rules registry and evaluator.
pub struct RulesEngine {
    tables: Cache<String, Arc<DecisionTable>>,
}

impl Default for RulesEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl RulesEngine {
    pub fn new() -> Self {
        Self {
            tables: Cache::builder().max_capacity(1_024).build(),
        }
    }

    /// Register or hot-swap a compiled JSON Decision Table under `key`.
    pub fn register_rule(
        &self,
        key: &str,
        decision_json: serde_json::Value,
    ) -> Result<(), RuntimeError> {
        let table: DecisionTable = serde_json::from_value(decision_json).map_err(|e| {
            RuntimeError::Internal(format!("Invalid decision table '{}': {e}", key))
        })?;
        self.tables
            .insert(key.trim().to_ascii_lowercase(), Arc::new(table));
        Ok(())
    }

    /// Remove a registered decision table from L1 cache.
    pub fn remove_rule(&self, key: &str) {
        self.tables.invalidate(&key.trim().to_ascii_lowercase());
    }

    /// Check if a decision table is registered.
    pub fn has_rule(&self, key: &str) -> bool {
        self.tables.contains_key(&key.trim().to_ascii_lowercase())
    }

    /// List all resident rule keys.
    pub fn list_rules(&self) -> Vec<String> {
        self.tables.iter().map(|(k, _)| (*k).clone()).collect()
    }

    /// Evaluate a registered decision table by `key` against JSON input `context`.
    pub fn evaluate(
        &self,
        key: &str,
        context: serde_json::Value,
    ) -> Result<serde_json::Value, RuntimeError> {
        let table = self
            .tables
            .get(&key.trim().to_ascii_lowercase())
            .ok_or_else(|| RuntimeError::NotFound("DecisionRule".to_string(), key.to_string()))?;
        evaluate_decision_table(&table, &context)
    }

    /// Evaluate an inline decision table JSON payload directly without registering it.
    pub fn evaluate_inline(
        &self,
        decision_json: serde_json::Value,
        context: serde_json::Value,
    ) -> Result<serde_json::Value, RuntimeError> {
        let table: DecisionTable = serde_json::from_value(decision_json).map_err(|e| {
            RuntimeError::Internal(format!("Invalid inline decision table: {e}"))
        })?;
        evaluate_decision_table(&table, &context)
    }
}

fn enforce_rules_budgets(
    table: &DecisionTable,
    context: &serde_json::Value,
) -> Result<(), RuntimeError> {
    if table.rules.len() > MAX_RULES_PER_TABLE {
        return Err(RuntimeError::Execution(format!(
            "Decision table has {} rules; maximum allowed is {}",
            table.rules.len(),
            MAX_RULES_PER_TABLE
        )));
    }
    let context_bytes = serde_json::to_vec(context)
        .map(|v| v.len())
        .unwrap_or(0);
    if context_bytes > MAX_RULES_CONTEXT_BYTES {
        return Err(RuntimeError::Execution(format!(
            "Rules context is {context_bytes} bytes; maximum allowed is {MAX_RULES_CONTEXT_BYTES}"
        )));
    }
    Ok(())
}

/// Core pure-Rust evaluator built on GoRules `zen-expression` standard + unary expressions.
pub fn evaluate_decision_table(
    table: &DecisionTable,
    context: &serde_json::Value,
) -> Result<serde_json::Value, RuntimeError> {
    enforce_rules_budgets(table, context)?;
    let root_var = if context.is_object() {
        Variable::from(context.clone())
    } else {
        Variable::empty_object()
    };

    // Resolve each input column's selector expression once before looping over rules.
    let mut resolved_inputs: Vec<(&str, Variable)> = Vec::with_capacity(table.inputs.len());
    for col in &table.inputs {
        let selector = col.field.as_deref().unwrap_or(&col.id).trim();
        let val = if selector.is_empty() {
            Variable::Null
        } else if let Some(direct) = root_var.dot(selector) {
            direct
        } else {
            evaluate_expression(selector, root_var.shallow_clone()).unwrap_or(Variable::Null)
        };
        resolved_inputs.push((&col.id, val));
    }

    // Detach only the shallow top-level map once so inserting `$` never mutates `root_var`
    // and avoids cloning the entire context map per rule/column cell.
    let unary_ctx = root_var.depth_clone(1);
    let mut matched_outputs = Vec::new();

    for rule in &table.rules {
        let mut row_matches = true;

        for (col_id, col_val) in &resolved_inputs {
            let cond = rule.inputs.get(*col_id).map(|s| s.trim()).unwrap_or("");
            if cond.is_empty() {
                continue; // Blank cell = wildcard (always matches)
            }

            unary_ctx.dot_insert("$", col_val.shallow_clone());

            let matched = evaluate_unary_expression(cond, unary_ctx.shallow_clone()).map_err(|e| {
                RuntimeError::Internal(format!(
                    "Decision rule condition '{}' failed for input '{}': {e:?}",
                    cond, col_id
                ))
            })?;

            if !matched {
                row_matches = false;
                break;
            }
        }

        if row_matches {
            let mut out_obj = serde_json::Map::new();
            for col in &table.outputs {
                let out_key = col.field.as_deref().unwrap_or(&col.id).to_string();
                if let Some(raw_val) = rule.outputs.get(&col.id) {
                    let evaluated = match raw_val {
                        serde_json::Value::String(expr_or_str) => {
                            let s = expr_or_str.trim();
                            if s.is_empty() {
                                serde_json::Value::Null
                            } else {
                                match evaluate_expression(s, root_var.shallow_clone()) {
                                    Ok(v) => v.to_value(),
                                    Err(_) => raw_val.clone(),
                                }
                            }
                        }
                        other => other.clone(),
                    };
                    out_obj.insert(out_key, evaluated);
                }
            }
            let out_val = serde_json::Value::Object(out_obj);
            match table.hit_policy {
                HitPolicy::First => return Ok(out_val),
                HitPolicy::Collect => {
                    if matched_outputs.len() >= MAX_COLLECT_RESULTS {
                        return Err(RuntimeError::Execution(format!(
                            "Decision table Collect hit policy exceeded {MAX_COLLECT_RESULTS} matching rows"
                        )));
                    }
                    matched_outputs.push(out_val);
                }
            }
        }
    }

    match table.hit_policy {
        HitPolicy::First => Ok(serde_json::Value::Null),
        HitPolicy::Collect => Ok(serde_json::json!({ "results": matched_outputs })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_rules_engine_first_hit_pricing_decision_table() {
        let engine = RulesEngine::new();
        let pricing_table = serde_json::json!({
            "name": "B2B Tiered Discount & Approval",
            "hitPolicy": "first",
            "inputs": [
                { "id": "country" },
                { "id": "orderTotal", "field": "order.total" }
            ],
            "outputs": [
                { "id": "discountPct" },
                { "id": "netAmount" },
                { "id": "requiresApproval" }
            ],
            "rules": [
                {
                    "id": "r1",
                    "description": "Large Indian Enterprise Order",
                    "inputs": {
                        "country": "\"IN\"",
                        "orderTotal": ">= 100000"
                    },
                    "outputs": {
                        "discountPct": 15,
                        "netAmount": "order.total * 0.85",
                        "requiresApproval": true
                    }
                },
                {
                    "id": "r2",
                    "description": "Mid-size Indian Order",
                    "inputs": {
                        "country": "\"IN\"",
                        "orderTotal": "[10000..100000)"
                    },
                    "outputs": {
                        "discountPct": 5,
                        "netAmount": "order.total * 0.95",
                        "requiresApproval": false
                    }
                },
                {
                    "id": "r_default",
                    "inputs": {},
                    "outputs": {
                        "discountPct": 0,
                        "netAmount": "order.total",
                        "requiresApproval": false
                    }
                }
            ]
        });

        engine
            .register_rule("b2b_pricing", pricing_table)
            .expect("register_rule");
        assert!(engine.has_rule("b2b_pricing"));

        let res1 = engine
            .evaluate(
                "b2b_pricing",
                serde_json::json!({ "country": "IN", "order": { "total": 200000 } }),
            )
            .expect("evaluate enterprise tier");
        assert_eq!(res1["discountPct"], serde_json::json!(15));
        assert_eq!(res1["requiresApproval"], serde_json::json!(true));
        assert_eq!(res1["netAmount"], serde_json::json!(170000));

        let res2 = engine
            .evaluate(
                "b2b_pricing",
                serde_json::json!({ "country": "IN", "order": { "total": 20000 } }),
            )
            .expect("evaluate mid tier");
        assert_eq!(res2["discountPct"], serde_json::json!(5));
        assert_eq!(res2["requiresApproval"], serde_json::json!(false));

        let res_fallback = engine
            .evaluate(
                "b2b_pricing",
                serde_json::json!({ "country": "US", "order": { "total": 500 } }),
            )
            .expect("evaluate fallback");
        assert_eq!(res_fallback["discountPct"], serde_json::json!(0));
        assert_eq!(res_fallback["netAmount"], serde_json::json!(500));
    }

    #[test]
    fn rules_budget_rejects_oversized_table() {
        let mut rules = Vec::with_capacity(MAX_RULES_PER_TABLE + 1);
        for i in 0..=MAX_RULES_PER_TABLE {
            rules.push(DecisionRuleRow {
                id: Some(format!("r{i}")),
                description: None,
                inputs: Default::default(),
                outputs: Default::default(),
            });
        }
        let table = DecisionTable {
            name: Some("too_big".into()),
            hit_policy: HitPolicy::First,
            inputs: vec![],
            outputs: vec![],
            rules,
        };
        let err = evaluate_decision_table(&table, &serde_json::json!({}))
            .expect_err("oversized table must fail");
        assert!(err.to_string().contains("maximum allowed"), "{err}");
    }

    #[test]
    fn test_rules_engine_collect_hit_policy() {
        let engine = RulesEngine::new();
        let tax_rules = serde_json::json!({
            "hitPolicy": "collect",
            "inputs": [{ "id": "category" }],
            "outputs": [{ "id": "surchargeCode" }, { "id": "rate" }],
            "rules": [
                {
                    "inputs": { "category": "\"LUXURY\", \"AUTO\"" },
                    "outputs": { "surchargeCode": "\"GST_28\"", "rate": 28 }
                },
                {
                    "inputs": { "category": "\"LUXURY\"" },
                    "outputs": { "surchargeCode": "\"CESS_12\"", "rate": 12 }
                }
            ]
        });

        let out = engine
            .evaluate_inline(tax_rules, serde_json::json!({ "category": "LUXURY" }))
            .expect("evaluate collect");
        let results = out["results"].as_array().expect("results array");
        assert_eq!(results.len(), 2);
        assert_eq!(results[0]["surchargeCode"], serde_json::json!("GST_28"));
        assert_eq!(results[1]["surchargeCode"], serde_json::json!("CESS_12"));
    }
}
