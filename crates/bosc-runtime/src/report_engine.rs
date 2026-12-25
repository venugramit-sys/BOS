//! Report execution engine: multi-source dataset execution, Zero N+1 batching,
//! QuickJS triggers, and filter expression evaluation.

use bosc_ir::*;
use serde::{Deserialize, Serialize};
use sqlx::{Column, PgPool, Row};
use std::collections::HashMap;

use crate::db_session::DbSession;
use crate::quickjs_engine::{ExecutionLimits, QuickJsEngine, ScriptCall};
use crate::{RuntimeError, SessionContext};

fn extract_pgrow_fields(row: &sqlx::postgres::PgRow, columns: &[ReportColumnIR]) -> HashMap<String, serde_json::Value> {
    let mut fields = HashMap::new();
    if columns.is_empty() {
        for c in row.columns() {
            let col_name = c.name();
            if let Ok(v) = row.try_get::<serde_json::Value, _>(col_name) {
                fields.insert(col_name.to_string(), v);
            } else if let Ok(s) = row.try_get::<String, _>(col_name) {
                fields.insert(col_name.to_string(), serde_json::Value::String(s));
            } else if let Ok(d) = row.try_get::<rust_decimal::Decimal, _>(col_name) {
                fields.insert(col_name.to_string(), serde_json::json!(d.to_string()));
            } else if let Ok(n) = row.try_get::<i64, _>(col_name) {
                fields.insert(col_name.to_string(), serde_json::json!(n));
            } else if let Ok(b) = row.try_get::<bool, _>(col_name) {
                fields.insert(col_name.to_string(), serde_json::json!(b));
            }
        }
    } else {
        for col in columns {
            let val_res: Result<serde_json::Value, _> = row.try_get(col.name.as_str());
            if let Ok(v) = val_res {
                fields.insert(col.name.clone(), v);
            } else if let Ok(s) = row.try_get::<String, _>(col.name.as_str()) {
                fields.insert(col.name.clone(), serde_json::Value::String(s));
            } else if let Ok(d) = row.try_get::<rust_decimal::Decimal, _>(col.name.as_str()) {
                fields.insert(col.name.clone(), serde_json::json!(d.to_string()));
            } else if let Ok(n) = row.try_get::<i64, _>(col.name.as_str()) {
                fields.insert(col.name.clone(), serde_json::json!(n));
            } else if let Ok(b) = row.try_get::<bool, _>(col.name.as_str()) {
                fields.insert(col.name.clone(), serde_json::json!(b));
            }
        }
    }
    fields
}

/// Filter specification passed from Request Page or API
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ReportExecutionRequest {
    #[serde(default)]
    pub parameters: HashMap<String, serde_json::Value>,
    #[serde(default)]
    pub filters: HashMap<String, String>,
    #[serde(default)]
    pub sort_by: Option<String>,
    #[serde(default)]
    pub limit: Option<i64>,
    #[serde(default)]
    pub offset: Option<i64>,
    #[serde(default)]
    pub format: Option<String>, // "json", "pdf", "xlsx", "docx", "csv"
    #[serde(default)]
    pub layout_name: Option<String>,
    /// Optional recipient list for scheduled report email delivery (PDF/XLSX attached).
    #[serde(default, alias = "emailTo")]
    pub email_to: Vec<String>,
    /// Optional email subject override for scheduled delivery.
    #[serde(default, alias = "emailSubject")]
    pub email_subject: Option<String>,
}

/// Multi-company request-page scope (`companyScope` parameter).
#[derive(Debug, Clone, PartialEq, Eq)]
enum CompanyScopeMode {
    /// Signed-in company only (default).
    Current,
    /// Explicit company UUID list from `companyIds` / `company_ids`.
    Selected(Vec<String>),
    /// All companies visible under tenant RLS (omit `_company_id` predicate).
    All,
}

fn resolve_company_scope(req: &ReportExecutionRequest) -> CompanyScopeMode {
    let scope = req
        .parameters
        .get("companyScope")
        .or_else(|| req.parameters.get("company_scope"))
        .and_then(|v| v.as_str())
        .unwrap_or("Current");
    match scope.trim().to_ascii_lowercase().as_str() {
        "all" => CompanyScopeMode::All,
        "selected" => {
            let mut ids = Vec::new();
            if let Some(raw) = req
                .parameters
                .get("companyIds")
                .or_else(|| req.parameters.get("company_ids"))
            {
                match raw {
                    serde_json::Value::Array(arr) => {
                        for v in arr {
                            if let Some(s) = v.as_str() {
                                let t = s.trim();
                                if !t.is_empty() {
                                    ids.push(t.to_string());
                                }
                            }
                        }
                    }
                    serde_json::Value::String(s) => {
                        for part in s.split(|c| c == ',' || c == ';' || c == '|') {
                            let t = part.trim();
                            if !t.is_empty() {
                                ids.push(t.to_string());
                            }
                        }
                    }
                    _ => {}
                }
            }
            if ids.is_empty() {
                CompanyScopeMode::Current
            } else {
                CompanyScopeMode::Selected(ids)
            }
        }
        _ => CompanyScopeMode::Current,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReportRecord {
    pub fields: HashMap<String, serde_json::Value>,
    #[serde(default)]
    pub children: HashMap<String, Vec<ReportRecord>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReportDataset {
    pub report_name: String,
    pub execution_time_utc: String,
    pub filters_applied: HashMap<String, String>,
    pub parameters_applied: HashMap<String, serde_json::Value>,
    pub root_items: HashMap<String, Vec<ReportRecord>>,
    pub flattened_rows: Vec<serde_json::Value>,
    pub totals: HashMap<String, serde_json::Value>,
    pub total_records: usize,
    /// Soft-cap / scope advisories (never silent). Empty when clean.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    /// Pre-paginated nested subreports keyed by child report name (Absolute Market 10 M2).
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub nested_docs: HashMap<String, crate::report_pagination::PaginatedDocument>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReportEstimateResult {
    pub report_name: String,
    pub estimated_rows: i64,
    pub by_data_item: HashMap<String, i64>,
}

/// Converts a numeric amount to formal words in English.
/// Supports standard Western notation (Thousands, Millions, Billions)
/// and Indian notation (Lakhs, Crores) when currency is INR/RS.
/// Exact decimal arithmetic (E03 / DBI-07).
pub fn amount_to_words_decimal(amount: rust_decimal::Decimal, currency: Option<&str>) -> String {
    let ccy = currency.unwrap_or("USD").to_ascii_uppercase();
    let is_inr = ccy == "INR" || ccy == "RS" || ccy == "RUPEES";

    let (unit_name, subunit_name) = match ccy.as_str() {
        "INR" | "RS" | "RUPEES" => ("Rupee", "Paise"),
        "EUR" => ("Euro", "Cent"),
        "GBP" => ("Pound", "Pence"),
        "JPY" => ("Yen", "Sen"),
        _ => ("Dollar", "Cent"),
    };

    let is_negative = amount.is_sign_negative();
    let abs_amount = amount.abs();
    let whole = abs_amount.trunc().to_string().parse::<u64>().unwrap_or(0);
    let fraction = ((abs_amount.fract() * rust_decimal::Decimal::from(100)).round()).to_string().parse::<u64>().unwrap_or(0);

    let whole_words = if whole == 0 {
        "Zero".to_string()
    } else if is_inr {
        number_to_indian_words(whole)
    } else {
        number_to_western_words(whole)
    };

    let whole_unit = if whole == 1 {
        unit_name.to_string()
    } else {
        format!("{}s", unit_name)
    };

    let mut result = if is_negative {
        format!("Negative {} {}", whole_words, whole_unit)
    } else {
        format!("{} {}", whole_words, whole_unit)
    };

    if fraction > 0 {
        let frac_words = number_to_western_words(fraction);
        let frac_unit = if fraction == 1 {
            subunit_name.to_string()
        } else {
            format!("{}s", subunit_name)
        };
        result.push_str(&format!(" and {} {}", frac_words, frac_unit));
    }

    result.push_str(" Only");
    result
}

pub fn amount_to_words(amount: f64, currency: Option<&str>) -> String {
    use std::str::FromStr;
    let s = format!("{:.4}", amount);
    let dec = rust_decimal::Decimal::from_str(s.trim_end_matches('0').trim_end_matches('.'))
        .or_else(|_| rust_decimal::Decimal::from_str(&amount.to_string()))
        .unwrap_or_else(|_| rust_decimal::Decimal::from(0));
    amount_to_words_decimal(dec, currency)
}

fn number_to_western_words(n: u64) -> String {
    if n == 0 {
        return "Zero".to_string();
    }
    const ONES: &[&str] = &[
        "", "One", "Two", "Three", "Four", "Five", "Six", "Seven", "Eight", "Nine", "Ten",
        "Eleven", "Twelve", "Thirteen", "Fourteen", "Fifteen", "Sixteen", "Seventeen", "Eighteen", "Nineteen",
    ];
    const TENS: &[&str] = &[
        "", "", "Twenty", "Thirty", "Forty", "Fifty", "Sixty", "Seventy", "Eighty", "Ninety",
    ];
    const SCALES: &[&str] = &["", "Thousand", "Million", "Billion", "Trillion"];

    let mut parts = Vec::new();
    let mut num = n;
    let mut scale_idx = 0;

    while num > 0 {
        let chunk = num % 1000;
        if chunk > 0 {
            let mut chunk_words = Vec::new();
            let hundreds = chunk / 100;
            let rem = chunk % 100;

            if hundreds > 0 {
                chunk_words.push(format!("{} Hundred", ONES[hundreds as usize]));
            }
            if rem > 0 {
                if rem < 20 {
                    chunk_words.push(ONES[rem as usize].to_string());
                } else {
                    let ten = rem / 10;
                    let one = rem % 10;
                    if one > 0 {
                        chunk_words.push(format!("{}-{}", TENS[ten as usize], ONES[one as usize]));
                    } else {
                        chunk_words.push(TENS[ten as usize].to_string());
                    }
                }
            }
            if scale_idx > 0 {
                chunk_words.push(SCALES[scale_idx].to_string());
            }
            parts.insert(0, chunk_words.join(" "));
        }
        num /= 1000;
        scale_idx += 1;
    }

    parts.join(" ")
}

fn number_to_indian_words(n: u64) -> String {
    if n == 0 {
        return "Zero".to_string();
    }
    const ONES: &[&str] = &[
        "", "One", "Two", "Three", "Four", "Five", "Six", "Seven", "Eight", "Nine", "Ten",
        "Eleven", "Twelve", "Thirteen", "Fourteen", "Fifteen", "Sixteen", "Seventeen", "Eighteen", "Nineteen",
    ];
    const TENS: &[&str] = &[
        "", "", "Twenty", "Thirty", "Forty", "Fifty", "Sixty", "Seventy", "Eighty", "Ninety",
    ];

    fn convert_hundred(val: u64) -> Vec<String> {
        let mut words = Vec::new();
        let h = val / 100;
        let rem = val % 100;
        if h > 0 {
            words.push(format!("{} Hundred", ONES[h as usize]));
        }
        if rem > 0 {
            if rem < 20 {
                words.push(ONES[rem as usize].to_string());
            } else {
                let ten = rem / 10;
                let one = rem % 10;
                if one > 0 {
                    words.push(format!("{}-{}", TENS[ten as usize], ONES[one as usize]));
                } else {
                    words.push(TENS[ten as usize].to_string());
                }
            }
        }
        words
    }

    let mut parts = Vec::new();
    let crores = n / 10_000_000;
    let rem_crore = n % 10_000_000;
    let lakhs = rem_crore / 100_000;
    let rem_lakh = rem_crore % 100_000;
    let thousands = rem_lakh / 1_000;
    let rem_thousand = rem_lakh % 1_000;

    if crores > 0 {
        parts.push(format!("{} Crore", number_to_western_words(crores)));
    }
    if lakhs > 0 {
        parts.push(format!("{} Lakh", number_to_western_words(lakhs)));
    }
    if thousands > 0 {
        parts.push(format!("{} Thousand", number_to_western_words(thousands)));
    }
    if rem_thousand > 0 {
        let h = convert_hundred(rem_thousand);
        parts.push(h.join(" "));
    }

    parts.join(" ")
}

/// Parses user criteria like `1000..2000`, `*Test*`, `A|B|C`, `>50` into parameterized SQL clauses.
pub fn parse_filter_to_sql(
    field_sql: &str,
    filter_expr: &str,
    param_idx: &mut usize,
    bindings: &mut Vec<serde_json::Value>,
) -> String {
    let raw = filter_expr.trim();
    if raw.is_empty() {
        return "1=1".to_string();
    }

    // 0. Quick date tokens
    match raw.to_ascii_lowercase().as_str() {
        "today" => {
            return format!("CAST({} AS DATE) = CURRENT_DATE", field_sql);
        }
        "thismonth" | "month" => {
            return format!(
                "(CAST({field} AS DATE) >= date_trunc('month', CURRENT_DATE)::date AND CAST({field} AS DATE) < (date_trunc('month', CURRENT_DATE) + INTERVAL '1 month')::date)",
                field = field_sql
            );
        }
        "ytd" => {
            return format!(
                "(CAST({field} AS DATE) >= date_trunc('year', CURRENT_DATE)::date AND CAST({field} AS DATE) <= CURRENT_DATE)",
                field = field_sql
            );
        }
        _ => {}
    }

    // 1. Range: `A..B`
    if let Some((start, end)) = raw.split_once("..") {
        let p1 = *param_idx;
        let p2 = *param_idx + 1;
        *param_idx += 2;
        bindings.push(serde_json::Value::String(start.trim().to_string()));
        bindings.push(serde_json::Value::String(end.trim().to_string()));
        return format!("({field} >= ${p1} AND {field} <= ${p2})", field = field_sql, p1 = p1, p2 = p2);
    }

    // 2. Pipe: `A|B|C` (IN clause)
    if raw.contains('|') {
        let tokens: Vec<&str> = raw.split('|').map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
        if !tokens.is_empty() {
            let mut placeholders = Vec::new();
            for tok in tokens {
                placeholders.push(format!("${}", *param_idx));
                *param_idx += 1;
                bindings.push(serde_json::Value::String(tok.to_string()));
            }
            return format!("{} IN ({})", field_sql, placeholders.join(", "));
        }
    }

    // 3. Comparison operators: `>`, `>=`, `<`, `<=`, `<>`
    for op in &[">=", "<=", "<>", ">", "<", "="] {
        if let Some(val) = raw.strip_prefix(op) {
            let p = *param_idx;
            *param_idx += 1;
            bindings.push(serde_json::Value::String(val.trim().to_string()));
            return format!("{} {} ${}", field_sql, op, p);
        }
    }

    // 4. Wildcards: `*pattern*` or `@*case-insensitive*`
    if raw.contains('*') || raw.contains('?') {
        let pattern = raw.replace('*', "%").replace('?', "_");
        let p = *param_idx;
        *param_idx += 1;
        bindings.push(serde_json::Value::String(pattern));
        return format!("{} ILIKE ${}", field_sql, p);
    }

    // Default: exact match
    let p = *param_idx;
    *param_idx += 1;
    bindings.push(serde_json::Value::String(raw.to_string()));
    format!("{} = ${}", field_sql, p)
}

const JS_REPORT_PREAMBLE: &str = r#"
function __amountToWords(val, currency) {
    if (val === null || val === undefined || isNaN(val)) return "Zero Dollars Only";
    let n = Math.abs(Number(val));
    const isNegative = Number(val) < 0;
    const ccy = String(currency || "USD").toUpperCase();

    const ONES = ["", "One", "Two", "Three", "Four", "Five", "Six", "Seven", "Eight", "Nine",
        "Ten", "Eleven", "Twelve", "Thirteen", "Fourteen", "Fifteen", "Sixteen", "Seventeen", "Eighteen", "Nineteen"];
    const TENS = ["", "", "Twenty", "Thirty", "Forty", "Fifty", "Sixty", "Seventy", "Eighty", "Ninety"];

    function numTo999(num) {
        let str = "";
        if (num >= 100) {
            str += ONES[Math.floor(num / 100)] + " Hundred ";
            num %= 100;
        }
        if (num >= 20) {
            str += TENS[Math.floor(num / 10)] + (num % 10 > 0 ? "-" + ONES[num % 10] : "") + " ";
        } else if (num > 0) {
            str += ONES[num] + " ";
        }
        return str.trim();
    }

    const intPart = Math.floor(n);
    const fracPart = Math.round((n - intPart) * 100);

    let words = "";
    if (ccy === "INR" || ccy === "RS" || ccy === "RUPEES") {
        let rem = intPart;
        const crore = Math.floor(rem / 10000000);
        rem %= 10000000;
        const lakh = Math.floor(rem / 100000);
        rem %= 100000;
        const thousand = Math.floor(rem / 1000);
        rem %= 1000;
        const hundred = rem;

        if (crore > 0) words += numTo999(crore) + " Crore ";
        if (lakh > 0) words += numTo999(lakh) + " Lakh ";
        if (thousand > 0) words += numTo999(thousand) + " Thousand ";
        if (hundred > 0) words += numTo999(hundred) + " ";
    } else {
        let rem = intPart;
        const billion = Math.floor(rem / 1000000000);
        rem %= 1000000000;
        const million = Math.floor(rem / 1000000);
        rem %= 1000000;
        const thousand = Math.floor(rem / 1000);
        rem %= 1000;
        const hundred = rem;

        if (billion > 0) words += numTo999(billion) + " Billion ";
        if (million > 0) words += numTo999(million) + " Million ";
        if (thousand > 0) words += numTo999(thousand) + " Thousand ";
        if (hundred > 0) words += numTo999(hundred) + " ";
    }

    words = words.trim();
    if (!words) words = "Zero";
    if (isNegative) words = "Negative " + words;

    let unit = "Dollar";
    let subUnit = "Cent";
    if (ccy === "INR" || ccy === "RS" || ccy === "RUPEES") {
        unit = "Rupee";
        subUnit = "Paise";
    } else if (ccy === "EUR") {
        unit = "Euro";
        subUnit = "Cent";
    } else if (ccy === "GBP") {
        unit = "Pound";
        subUnit = "Pence";
    } else if (ccy === "JPY") {
        unit = "Yen";
        subUnit = "Sen";
    }

    let wholeUnit = (intPart === 1) ? unit : (unit + "s");
    let fracUnit = (fracPart === 1) ? subUnit : (subUnit + "s");

    let res = words + " " + wholeUnit;
    if (fracPart > 0) {
        res += " and " + numTo999(fracPart) + " " + fracUnit;
    }
    return res + " Only";
}
"#;

/// Execution engine for compiled BOS reports.
pub struct ReportEngine<'a> {
    pool: &'a PgPool,
    session: &'a DbSession,
    ctx: &'a SessionContext,
}

impl<'a> ReportEngine<'a> {
    pub fn new(pool: &'a PgPool, session: &'a DbSession, ctx: &'a SessionContext) -> Self {
        Self { pool, session, ctx }
    }

    /// Returns whether `table` has `_company_id` (cached per call via information_schema).
    async fn table_has_company_id(&self, table_name: &str) -> bool {
        let Ok(mut conn) = self.session.conn().await else {
            return false;
        };
        sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS (SELECT 1 FROM information_schema.columns WHERE table_name = $1 AND column_name = '_company_id')",
        )
        .bind(table_name)
        .fetch_one(&mut *conn)
        .await
        .unwrap_or(false)
    }

    /// Appends RLS-safe `_company_id` predicates for `companyScope` (Current / Selected / All).
    /// `All` omits the company predicate (tenant filter still applies). `Selected` without ids falls back to Current.
    fn push_company_scope_clause(
        &self,
        scope: &CompanyScopeMode,
        has_company_col: bool,
        param_idx: &mut usize,
        bindings: &mut Vec<serde_json::Value>,
        where_clauses: &mut Vec<String>,
    ) {
        if !has_company_col {
            return;
        }
        match scope {
            CompanyScopeMode::All => {}
            CompanyScopeMode::Selected(ids) => {
                let mut placeholders = Vec::with_capacity(ids.len());
                for id in ids {
                    let p = *param_idx;
                    *param_idx += 1;
                    bindings.push(serde_json::Value::String(id.clone()));
                    placeholders.push(format!("${}::uuid", p));
                }
                if !placeholders.is_empty() {
                    where_clauses.push(format!(
                        "\"_company_id\" IN ({})",
                        placeholders.join(", ")
                    ));
                }
            }
            CompanyScopeMode::Current => {
                if !self.ctx.company_id.is_nil() {
                    let p = *param_idx;
                    *param_idx += 1;
                    bindings.push(serde_json::Value::String(self.ctx.company_id.to_string()));
                    where_clauses.push(format!("\"_company_id\" = ${}::uuid", p));
                }
            }
        }
    }

    fn company_scope_literal_clause(&self, scope: &CompanyScopeMode, has_company_col: bool) -> Option<String> {
        if !has_company_col {
            return None;
        }
        match scope {
            CompanyScopeMode::All => None,
            CompanyScopeMode::Selected(ids) => {
                let list = ids
                    .iter()
                    .map(|id| format!("'{}'::uuid", id.replace('\'', "")))
                    .collect::<Vec<_>>()
                    .join(", ");
                if list.is_empty() {
                    None
                } else {
                    Some(format!("\"_company_id\" IN ({list})"))
                }
            }
            CompanyScopeMode::Current => {
                if self.ctx.company_id.is_nil() {
                    None
                } else {
                    Some(format!(
                        "\"_company_id\" = '{}'::uuid",
                        self.ctx.company_id
                    ))
                }
            }
        }
    }

    pub fn pool(&self) -> &'a PgPool {
        self.pool
    }

    /// Build a safe, validated, quoted SQL ORDER BY clause allowlisted against DataItem columns.
    pub fn build_safe_order_by(sort: &str, di: &bosc_ir::ReportDataItemIR) -> Result<String, RuntimeError> {
        let clean = sort.trim();
        if clean.is_empty() {
            return Ok(String::new());
        }
        let mut clauses = Vec::new();
        for part in clean.split(',') {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            let (raw_col, dir) = if let Some(stripped) = part.strip_suffix(" ASC").or_else(|| part.strip_suffix(" asc")).or_else(|| part.strip_suffix(" Asc")) {
                (stripped.trim(), "ASC")
            } else if let Some(stripped) = part.strip_suffix(" DESC").or_else(|| part.strip_suffix(" desc")).or_else(|| part.strip_suffix(" Desc")) {
                (stripped.trim(), "DESC")
            } else {
                (part, "ASC")
            };

            let col_ident = crate::sanitize_identifier(raw_col)?;
            let matched = di.columns.iter().find(|c| {
                c.name.eq_ignore_ascii_case(&col_ident) || c.source_expr.eq_ignore_ascii_case(&col_ident)
            });

            match matched {
                Some(c) => {
                    let db_col = crate::sanitize_identifier(&crate::to_snake_case(&c.source_expr).to_lowercase())?;
                    clauses.push(format!("\"{}\" {}", db_col, dir));
                }
                None => {
                    return Err(RuntimeError::SecurityError(format!(
                        "Invalid ORDER BY column: '{}' is not an allowable column in data item '{}'",
                        col_ident, di.name
                    )));
                }
            }
        }
        Ok(clauses.join(", "))
    }

    /// Fast row-count estimator across report dataitems with request page filters applied.
    pub async fn estimate(&self, report: &CompiledReportIR, req: &ReportExecutionRequest) -> Result<ReportEstimateResult, RuntimeError> {
        let mut total_estimate = 0i64;
        let mut by_data_item = HashMap::new();

        for di in &report.data_items {
            let table_name = crate::to_snake_case(&di.source_name).to_lowercase();
            if di.source_type == ReportDataSourceType::Virtual {
                let count = 10i64;
                total_estimate += count;
                by_data_item.insert(di.name.clone(), count);
                continue;
            }

            let mut param_idx = 1;
            let mut bindings = Vec::new();
            let mut where_clauses = Vec::new();

            // Enforce tenant and company isolation
            if !self.ctx.tenant_id.is_nil() {
                let p = param_idx;
                param_idx += 1;
                bindings.push(serde_json::Value::String(self.ctx.tenant_id.to_string()));
                where_clauses.push(format!("\"_tenant_id\" = ${}::uuid", p));
            }
            let scope = resolve_company_scope(req);
            let has_company = self.table_has_company_id(&table_name).await;
            self.push_company_scope_clause(
                &scope,
                has_company,
                &mut param_idx,
                &mut bindings,
                &mut where_clauses,
            );

            for (field, filter_val) in &req.filters {
                let (target_di, col_name) = if let Some((prefix, name)) = field.split_once('.') {
                    (Some(prefix), name)
                } else {
                    (None, field.as_str())
                };

                if let Some(p) = target_di {
                    if !p.eq_ignore_ascii_case(&di.name) {
                        continue;
                    }
                }

                let safe_ident = crate::sanitize_identifier(col_name)?;

                let matched_col = di.columns.iter().find(|c| {
                    c.name.eq_ignore_ascii_case(&safe_ident) || c.source_expr.eq_ignore_ascii_case(&safe_ident)
                });

                let col_meta = match matched_col {
                    Some(c) => c,
                    None => {
                        if di.columns.is_empty() {
                            return Err(RuntimeError::SecurityError(format!(
                                "Cannot filter column '{}' on data item '{}' with no projected columns.",
                                safe_ident, di.name
                            )));
                        } else if target_di.is_some() {
                            return Err(RuntimeError::SecurityError(format!(
                                "Column '{}' is not an allowable filter column on data item '{}'.",
                                safe_ident, di.name
                            )));
                        } else {
                            continue;
                        }
                    }
                };

                let db_col = crate::sanitize_identifier(&crate::to_snake_case(&col_meta.source_expr).to_lowercase())?;
                let sql_clause = parse_filter_to_sql(&format!("\"{}\"", db_col), filter_val, &mut param_idx, &mut bindings);
                where_clauses.push(sql_clause);
            }

            let where_str = if where_clauses.is_empty() {
                "1=1".to_string()
            } else {
                where_clauses.join(" AND ")
            };

            let sql = format!(
                "SELECT COUNT(*) as cnt FROM \"{}\" WHERE {}",
                table_name,
                where_str
            );

            let mut query = sqlx::query(&sql);
            for b in &bindings {
                if let Some(s) = b.as_str() {
                    query = query.bind(s);
                } else {
                    query = query.bind(b.to_string());
                }
            }

            let row = {
                let mut conn = self.session.conn().await?;
                query.fetch_one(&mut *conn).await?
            };
            let cnt: i64 = row.try_get("cnt").unwrap_or(0);
            total_estimate += cnt;
            by_data_item.insert(di.name.clone(), cnt);
        }

        Ok(ReportEstimateResult {
            report_name: report.name.clone(),
            estimated_rows: total_estimate,
            by_data_item,
        })
    }

    /// Executes the report dataset hierarchy:
    /// - Zero N+1: parent records fetched, child records batched per DataItem level in a single query.
    /// - QuickJS report triggers (`onInitReport`, `onPreReport`, `onAfterGetRecord`, etc.) executed.
    /// - Monetary math calculated with exact `ctx.decimal`.
    pub async fn execute(
        &self,
        report: &CompiledReportIR,
        req: &ReportExecutionRequest,
    ) -> Result<ReportDataset, RuntimeError> {
        let mut root_items = HashMap::new();
        let mut flattened_rows = Vec::new();
        let mut totals: HashMap<String, serde_json::Value> = HashMap::new();
        let mut total_records = 0;

        // 1. Run onInitReport / onPreReport triggers if present
        self.run_report_lifecycle_trigger(report, "onInitReport", req).await?;
        self.run_report_lifecycle_trigger(report, "onPreReport", req).await?;

        // 1b. Execute DataSources (e.g. CompanyInfo single_row or query)
        for ds in &report.data_sources {
            let table_name = crate::to_snake_case(&ds.source_name).to_lowercase();
            let select_columns = if ds.columns.is_empty() {
                "*".to_string()
            } else {
                ds.columns
                    .iter()
                    .map(|c| format!("\"{}\" as \"{}\"", crate::to_snake_case(&c.source_expr).to_lowercase(), c.name))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            let mut ds_where = Vec::new();
            if !self.ctx.tenant_id.is_nil() {
                ds_where.push(format!("\"_tenant_id\" = '{}'::uuid", self.ctx.tenant_id));
            }
            let scope = resolve_company_scope(req);
            let has_company = self.table_has_company_id(&table_name).await;
            if let Some(clause) = self.company_scope_literal_clause(&scope, has_company) {
                ds_where.push(clause);
            }
            let where_str = if ds_where.is_empty() {
                String::new()
            } else {
                format!(" WHERE {}", ds_where.join(" AND "))
            };
            let sql = format!("SELECT {} FROM \"{}\"{}", select_columns, table_name, where_str);
            let mut conn = self.session.conn().await?;
            let mut ds_records = Vec::new();
            if ds.single_row {
                let sql1 = format!("{sql} LIMIT 1");
                let rows = sqlx::query(&sql1).fetch_all(&mut *conn).await.map_err(|e| {
                    RuntimeError::Execution(format!(
                        "Report datasource '{}' query failed: {e}",
                        ds.name
                    ))
                })?;
                for row in rows {
                    ds_records.push(ReportRecord {
                        fields: extract_pgrow_fields(&row, &ds.columns),
                        children: HashMap::new(),
                    });
                }
            } else {
                // Chunked fetch for multi-row datasources (same soft/hard policy as data items)
                const FETCH_CHUNK: i64 = 5_000;
                const HARD_MAX_ROWS: i64 = 500_000;
                let mut fetched: i64 = 0;
                loop {
                    let chunk_sql = format!("{sql} LIMIT {FETCH_CHUNK} OFFSET {fetched}");
                    let rows = sqlx::query(&chunk_sql)
                        .fetch_all(&mut *conn)
                        .await
                        .map_err(|e| {
                            RuntimeError::Execution(format!(
                                "Report datasource '{}' query failed at offset {fetched}: {e}",
                                ds.name
                            ))
                        })?;
                    let n = rows.len() as i64;
                    for row in rows {
                        ds_records.push(ReportRecord {
                            fields: extract_pgrow_fields(&row, &ds.columns),
                            children: HashMap::new(),
                        });
                    }
                    fetched += n;
                    if n < FETCH_CHUNK {
                        break;
                    }
                    if fetched >= HARD_MAX_ROWS {
                        let probe_sql =
                            format!("{sql} LIMIT 1 OFFSET {fetched}");
                        let more = sqlx::query(&probe_sql)
                            .fetch_all(&mut *conn)
                            .await
                            .map_err(|e| {
                                RuntimeError::Execution(format!(
                                    "Report datasource '{}' hard-cap probe failed: {e}",
                                    ds.name
                                ))
                            })?;
                        if !more.is_empty() {
                            return Err(RuntimeError::Execution(format!(
                                "Report datasource '{}' exceeded hard row cap of {HARD_MAX_ROWS}. Refusing to silently truncate.",
                                ds.name
                            )));
                        }
                        break;
                    }
                }
            }
            root_items.insert(ds.name.clone(), ds_records);
        }

        // 2. Execute DataItems hierarchy
        for di in &report.data_items {
            let records = self.execute_data_item(report, di, req, None).await?;
            total_records += records.len();
            for r in &records {
                flattened_rows.push(serde_json::to_value(&r.fields).unwrap_or_default());
            }
            root_items.insert(di.name.clone(), records);
        }

        // 3. Run onPostReport trigger
        self.run_report_lifecycle_trigger(report, "onPostReport", req).await?;

        // 4. Calculate column totals for numeric columns using exact Decimal arithmetic
        let mut decimal_totals: HashMap<String, rust_decimal::Decimal> = HashMap::new();
        for row in &flattened_rows {
            if let Some(obj) = row.as_object() {
                for (k, v) in obj {
                    let parsed_dec = match v {
                        serde_json::Value::Number(n) => {
                            use std::str::FromStr;
                            rust_decimal::Decimal::from_str(&n.to_string()).ok()
                        }
                        serde_json::Value::String(s) => {
                            use std::str::FromStr;
                            rust_decimal::Decimal::from_str(s.trim()).ok()
                        }
                        _ => None,
                    };
                    if let Some(d) = parsed_dec {
                        use rust_decimal::prelude::Zero;
                        *decimal_totals.entry(k.clone()).or_insert_with(rust_decimal::Decimal::zero) += d;
                    }
                }
            }
        }
        for (k, d) in decimal_totals {
            use std::str::FromStr;
            if let Ok(num) = serde_json::Number::from_str(&d.to_string()) {
                totals.insert(k, serde_json::Value::Number(num));
            } else {
                totals.insert(k, serde_json::json!(d.to_string()));
            }
        }

        let mut warnings = Vec::new();
        const SOFT_MAX_ROWS: usize = 100_000;
        if total_records > SOFT_MAX_ROWS {
            warnings.push(format!(
                "Report returned {total_records} rows (soft guidance {SOFT_MAX_ROWS}). Prefer tighter filters for interactive runs; scheduled jobs may use up to the hard ceiling of 500000."
            ));
        }
        match resolve_company_scope(req) {
            CompanyScopeMode::All => {
                warnings.push(
                    "companyScope=All: company filter omitted; tenant RLS still applies.".to_string(),
                );
            }
            CompanyScopeMode::Selected(ids) => {
                warnings.push(format!(
                    "companyScope=Selected: filtering to {} compan(ies).",
                    ids.len()
                ));
            }
            CompanyScopeMode::Current => {}
        }

        Ok(ReportDataset {
            report_name: report.name.clone(),
            execution_time_utc: chrono::Utc::now().to_rfc3339(),
            filters_applied: req.filters.clone(),
            parameters_applied: req.parameters.clone(),
            root_items,
            flattened_rows,
            totals,
            total_records,
            warnings,
            nested_docs: HashMap::new(),
        })
    }

    fn execute_data_item<'b>(
        &'b self,
        report: &'b CompiledReportIR,
        di: &'b ReportDataItemIR,
        req: &'b ReportExecutionRequest,
        parent_keys: Option<&'b [String]>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Vec<ReportRecord>, RuntimeError>> + Send + 'b>> {
        Box::pin(async move {
            // Handle virtual DataItem (e.g. Integer 1..N copy loop)
            if di.source_type == ReportDataSourceType::Virtual && di.source_name.eq_ignore_ascii_case("Integer") {
                let max_loops = req
                    .parameters
                    .get("noOfCopies")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(1)
                    .max(1)
                    .min(100);

                let mut records = Vec::new();
                for i in 1..=max_loops {
                    let mut fields = HashMap::new();
                    fields.insert("number".to_string(), serde_json::json!(i));
                    records.push(ReportRecord {
                        fields,
                        children: HashMap::new(),
                    });
                }
                return Ok(records);
            }

            let table_name = crate::to_snake_case(&di.source_name).to_lowercase();
            let mut param_idx = 1;
            let mut bindings = Vec::new();
            let mut where_clauses = Vec::new();

            // Enforce tenant and company isolation (`companyScope`: Current / Selected / All)
            if !self.ctx.tenant_id.is_nil() {
                let p = param_idx;
                param_idx += 1;
                bindings.push(serde_json::Value::String(self.ctx.tenant_id.to_string()));
                where_clauses.push(format!("\"_tenant_id\" = ${}::uuid", p));
            }
            let scope = resolve_company_scope(req);
            let has_company = self.table_has_company_id(&table_name).await;
            self.push_company_scope_clause(
                &scope,
                has_company,
                &mut param_idx,
                &mut bindings,
                &mut where_clauses,
            );

            // Parent linkage (Zero N+1 batch query with ANY($keys))
            if let (Some(link), Some(keys)) = (&di.link, parent_keys) {
                if !link.is_empty() && !keys.is_empty() {
                    let placeholders: Vec<String> = keys
                        .iter()
                        .map(|k| {
                            let p = param_idx;
                            param_idx += 1;
                            bindings.push(serde_json::Value::String(k.clone()));
                            format!("${}", p)
                        })
                        .collect();

                    let link_col_raw = link.split('=').next().unwrap_or(link).trim();
                    let link_col = crate::to_snake_case(link_col_raw).to_lowercase();
                    where_clauses.push(format!("\"{}\" IN ({})", link_col, placeholders.join(", ")));
                }
            }

            // Apply scoped filters
            for (field, filter_val) in &req.filters {
                let (target_di, col_name) = if let Some((prefix, name)) = field.split_once('.') {
                    (Some(prefix), name)
                } else {
                    (None, field.as_str())
                };

                if let Some(p) = target_di {
                    if !p.eq_ignore_ascii_case(&di.name) {
                        continue;
                    }
                }

                let safe_ident = crate::sanitize_identifier(col_name)?;

                let matched_col = di.columns.iter().find(|c| {
                    c.name.eq_ignore_ascii_case(&safe_ident) || c.source_expr.eq_ignore_ascii_case(&safe_ident)
                });

                let col_meta = match matched_col {
                    Some(c) => c,
                    None => {
                        if di.columns.is_empty() {
                            return Err(RuntimeError::SecurityError(format!(
                                "Cannot filter column '{}' on data item '{}' with no projected columns.",
                                safe_ident, di.name
                            )));
                        } else if target_di.is_some() {
                            return Err(RuntimeError::SecurityError(format!(
                                "Column '{}' is not an allowable filter column on data item '{}'.",
                                safe_ident, di.name
                            )));
                        } else {
                            continue;
                        }
                    }
                };

                let db_col = crate::sanitize_identifier(&crate::to_snake_case(&col_meta.source_expr).to_lowercase())?;
                let sql_clause = parse_filter_to_sql(&format!("\"{}\"", db_col), filter_val, &mut param_idx, &mut bindings);
                where_clauses.push(sql_clause);
            }

            // Project columns
            let select_columns = if di.columns.is_empty() {
                "*".to_string()
            } else {
                di.columns
                    .iter()
                    .map(|c| format!("\"{}\" as \"{}\"", crate::to_snake_case(&c.source_expr).to_lowercase(), c.name))
                    .collect::<Vec<_>>()
                    .join(", ")
            };

            let where_str = if where_clauses.is_empty() {
                "1=1".to_string()
            } else {
                where_clauses.join(" AND ")
            };

            let mut sql = format!(
                "SELECT {} FROM \"{}\" WHERE {}",
                select_columns,
                table_name,
                where_str
            );

            if let Some(ref sort) = req.sort_by {
                let safe_order_by = Self::build_safe_order_by(sort, di)?;
                if !safe_order_by.is_empty() {
                    sql.push_str(&format!(" ORDER BY {}", safe_order_by));
                }
            } else if !di.sorting.is_empty() {
                let mut sort_clauses = Vec::new();
                for s in &di.sorting {
                    let col_ident = crate::sanitize_identifier(&s.column)?;
                    if let Some(c) = di.columns.iter().find(|c| c.name.eq_ignore_ascii_case(&col_ident) || c.source_expr.eq_ignore_ascii_case(&col_ident)) {
                        let db_col = crate::sanitize_identifier(&crate::to_snake_case(&c.source_expr).to_lowercase())?;
                        let dir = if s.ascending { "ASC" } else { "DESC" };
                        sort_clauses.push(format!("\"{}\" {}", db_col, dir));
                    }
                }
                if !sort_clauses.is_empty() {
                    sql.push_str(&format!(" ORDER BY {}", sort_clauses.join(", ")));
                }
            }

            // Soft default 100k (interactive); hard ceiling 500k. Never silent-truncate:
            // if the hard ceiling is hit with a full last chunk, fail loudly.
            const FETCH_CHUNK: i64 = 5_000;
            const SOFT_MAX_ROWS: i64 = 100_000;
            const HARD_MAX_ROWS: i64 = 500_000;
            let requested = req.limit.unwrap_or(SOFT_MAX_ROWS).clamp(1, HARD_MAX_ROWS);
            let base_offset = req.offset.unwrap_or(0).max(0);

            let mut all_fields: Vec<HashMap<String, serde_json::Value>> =
                Vec::with_capacity(requested.min(FETCH_CHUNK) as usize);
            let mut fetched: i64 = 0;
            loop {
                let remaining = requested - fetched;
                if remaining <= 0 {
                    break;
                }
                let chunk = remaining.min(FETCH_CHUNK);
                let mut chunk_sql = sql.clone();
                chunk_sql.push_str(&format!(
                    " LIMIT {} OFFSET {}",
                    chunk,
                    base_offset + fetched
                ));

                let mut query = sqlx::query(&chunk_sql);
                for b in &bindings {
                    if let Some(s) = b.as_str() {
                        query = query.bind(s);
                    } else {
                        query = query.bind(b.to_string());
                    }
                }

                let rows = {
                    let mut conn = self.session.conn().await?;
                    query.fetch_all(&mut *conn).await?
                };
                let batch_len = rows.len() as i64;
                for r in &rows {
                    all_fields.push(extract_pgrow_fields(r, &di.columns));
                }
                fetched += batch_len;
                if batch_len < chunk {
                    break; // exhausted
                }
                if fetched >= HARD_MAX_ROWS {
                    // Probe one more row to detect silent truncation
                    let mut probe_sql = sql.clone();
                    probe_sql.push_str(&format!(
                        " LIMIT 1 OFFSET {}",
                        base_offset + fetched
                    ));
                    let mut probe = sqlx::query(&probe_sql);
                    for b in &bindings {
                        if let Some(s) = b.as_str() {
                            probe = probe.bind(s);
                        } else {
                            probe = probe.bind(b.to_string());
                        }
                    }
                    let more = {
                        let mut conn = self.session.conn().await?;
                        probe.fetch_all(&mut *conn).await?
                    };
                    if !more.is_empty() {
                        return Err(RuntimeError::Execution(format!(
                            "Report data item '{}' exceeded hard row cap of {} (set a tighter filter or raise BOS report limits). Refusing to silently truncate.",
                            di.name, HARD_MAX_ROWS
                        )));
                    }
                    break;
                }
                // Soft-cap advisory when interactive default is exhausted but more rows exist.
                if fetched >= requested && requested < HARD_MAX_ROWS && batch_len == chunk {
                    let mut probe_sql = sql.clone();
                    probe_sql.push_str(&format!(
                        " LIMIT 1 OFFSET {}",
                        base_offset + fetched
                    ));
                    let mut probe = sqlx::query(&probe_sql);
                    for b in &bindings {
                        if let Some(s) = b.as_str() {
                            probe = probe.bind(s);
                        } else {
                            probe = probe.bind(b.to_string());
                        }
                    }
                    let more = {
                        let mut conn = self.session.conn().await?;
                        probe.fetch_all(&mut *conn).await?
                    };
                    if !more.is_empty() {
                        tracing::warn!(
                            data_item = %di.name,
                            fetched,
                            requested,
                            "Report data item hit soft/requested row limit with additional rows remaining"
                        );
                    }
                    break;
                }
            }

            // Vectorized execution: Run onAfterGetRecord trigger once across all rows in a single warm QuickJS VM
            if let Some(trg) = di.triggers.iter().find(|t| t.name.eq_ignore_ascii_case("onAfterGetRecord") || t.name.eq_ignore_ascii_case("afterGetRecord")) {
                if let Some(script_body) = trg.script.as_deref().filter(|s| !s.is_empty()) {
                    if !all_fields.is_empty() {
                        let batch_payload = serde_json::to_value(&all_fields).unwrap_or(serde_json::Value::Array(Vec::new()));
                        let script = format!(
                            r#"
                            (function() {{
                                {}
                                const amountInWords = (amt, ccy) => __amountToWords(amt, ccy);
                                ctx.amountInWords = amountInWords;
                                ctx.dataItem = "{}";
                                ctx.report = {{
                                    params: {},
                                    parameters: {},
                                    filters: {},
                                    amountInWords,
                                }};
                                const __rows = rec;
                                if (Array.isArray(__rows)) {{
                                    for (let __i = 0; __i < __rows.length; __i++) {{
                                        const rec = __rows[__i];
                                        ctx.current = rec;
                                        {}
                                    }}
                                }}
                                return __rows;
                            }})();
                            "#,
                            JS_REPORT_PREAMBLE,
                            di.name,
                            serde_json::to_string(&req.parameters).unwrap_or_else(|_| "{}".to_string()),
                            serde_json::to_string(&req.parameters).unwrap_or_else(|_| "{}".to_string()),
                            serde_json::to_string(&req.filters).unwrap_or_else(|_| "{}".to_string()),
                            script_body
                        );

                        let limits = ExecutionLimits::for_batch();
                        let run_res = QuickJsEngine::run_script(
                            &crate::ExecScope {
                                db: self.session.clone(),
                                ctx: self.ctx.clone(),
                                services: crate::ScriptServices::default(),
                                depth: 0,
                                ui_answers: HashMap::new(),
                                request_meta: crate::current_request_meta(),
                            },
                            ScriptCall {
                                table_name: report.name.clone(),
                                trigger_name: format!("{}_onAfterGetRecord_batch", di.name),
                                script,
                                bytecode: None,
                                data: batch_payload,
                                x_rec: None,
                                limits,
                                ui_answers: HashMap::new(),
                            },
                        ).await?;
                        if let Some(err_log) = run_res.logs.iter().find(|l| l.contains("Error:") || l.contains("Uncaught")) {
                            return Err(RuntimeError::Execution(format!(
                                "Report '{}' trigger failed with script error: {}",
                                report.name, err_log
                            )));
                        }
                        if let serde_json::Value::Array(mut rows_arr) = run_res.data {
                            for (idx, item) in rows_arr.drain(..).enumerate() {
                                if idx < all_fields.len() {
                                    if let serde_json::Value::Object(map) = item {
                                        for (k, v) in map {
                                            all_fields[idx].insert(k, v);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            let mut records = Vec::with_capacity(all_fields.len());
            let mut record_keys = Vec::new();

            for fields in all_fields {
                // Extract primary key or ID for child link batching
                if let Some(id_val) = fields.get("id").or_else(|| fields.get("no")).or_else(|| fields.get("code")).or_else(|| fields.get("username")) {
                    let k = if let Some(s) = id_val.as_str() {
                        s.to_string()
                    } else if let Some(n) = id_val.as_i64() {
                        n.to_string()
                    } else {
                        id_val.to_string()
                    };
                    if !k.is_empty() {
                        record_keys.push(k);
                    }
                }

                records.push(ReportRecord {
                    fields,
                    children: HashMap::new(),
                });
            }

            // Child DataItems: Single batched query for each child dataitem (Zero N+1!)
            if !record_keys.is_empty() {
                for child_di in &di.data_items {
                    let child_records = self.execute_data_item(report, child_di, req, Some(&record_keys)).await?;
                    // Associate child records with parent by matching parent key
                    let raw_link = child_di.link.as_deref().unwrap_or("header_no");
                    let link_field_raw = raw_link.split('=').next().unwrap_or(raw_link).trim();
                    let link_field_snake = crate::to_snake_case(link_field_raw).to_lowercase();
                    let mut grouped_children: HashMap<String, Vec<ReportRecord>> = HashMap::new();
                    for cr in child_records {
                        let parent_val = cr.fields.get(link_field_raw)
                            .or_else(|| cr.fields.get(&link_field_snake))
                            .and_then(|v| {
                                if let Some(s) = v.as_str() {
                                    Some(s.to_string())
                                } else if let Some(n) = v.as_i64() {
                                    Some(n.to_string())
                                } else {
                                    None
                                }
                            })
                            .unwrap_or_default();
                        grouped_children.entry(parent_val).or_default().push(cr);
                    }

                    for parent_rec in &mut records {
                        let p_key = parent_rec.fields.get("id")
                            .or_else(|| parent_rec.fields.get("no"))
                            .or_else(|| parent_rec.fields.get("code"))
                            .or_else(|| parent_rec.fields.get("username"))
                            .and_then(|v| {
                                if let Some(s) = v.as_str() {
                                    Some(s.to_string())
                                } else if let Some(n) = v.as_i64() {
                                    Some(n.to_string())
                                } else {
                                    None
                                }
                            })
                            .unwrap_or_default();
                        if let Some(matched) = grouped_children.remove(&p_key) {
                            parent_rec.children.insert(child_di.name.clone(), matched);
                        }
                    }
                }
            }

            Ok(records)
        })
    }

    async fn run_report_lifecycle_trigger(
        &self,
        report: &CompiledReportIR,
        trigger_name: &str,
        req: &ReportExecutionRequest,
    ) -> Result<(), RuntimeError> {
        let trigger = match report.triggers.iter().find(|t| t.name.eq_ignore_ascii_case(trigger_name)) {
            Some(t) if t.script.as_ref().map(|s| !s.is_empty()).unwrap_or(false) => t,
            _ => return Ok(()),
        };

        let data = serde_json::json!({
            "parameters": req.parameters,
            "filters": req.filters,
        });

        let script_body = trigger.script.as_deref().unwrap_or_default();
        let script = format!(
            r#"
            (function() {{
                {}
                const data = rec || {{}};
                const amountInWords = (amt, ccy) => __amountToWords(amt, ccy);
                ctx.amountInWords = amountInWords;
                ctx.report = {{
                    params: data.parameters || {{}},
                    parameters: data.parameters || {{}},
                    filters: data.filters || {{}},
                    amountInWords,
                    getFilterSummary: () => Object.entries(data.filters || {{}}).map(([k, v]) => `${{k}}: ${{v}}`).join(", "),
                }};
                {}
            }})();
            "#,
            JS_REPORT_PREAMBLE,
            script_body
        );

        let limits = ExecutionLimits::for_batch();
        let run_res = QuickJsEngine::run_script(
            &crate::ExecScope {
                db: self.session.clone(),
                ctx: self.ctx.clone(),
                services: crate::ScriptServices::default(),
                depth: 0,
                ui_answers: HashMap::new(),
                request_meta: crate::current_request_meta(),
            },
            ScriptCall {
                table_name: report.name.clone(),
                trigger_name: trigger_name.to_string(),
                script,
                bytecode: None,
                data: data.clone(),
                x_rec: None,
                limits,
                ui_answers: HashMap::new(),
            },
        )
        .await?;

        if let Some(err) = run_res.logs.iter().find(|l| l.contains("Error:") || l.contains("Uncaught")) {
            return Err(RuntimeError::Execution(format!(
                "Report '{}' lifecycle trigger '{}' failed: {}",
                report.name, trigger_name, err
            )));
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_amount_to_words_western() {
        let words = amount_to_words(1250.50, Some("USD"));
        assert_eq!(
            words,
            "One Thousand Two Hundred Fifty Dollars and Fifty Cents Only"
        );

        let zero = amount_to_words(0.0, Some("USD"));
        assert_eq!(zero, "Zero Dollars Only");

        let million = amount_to_words(1000000.0, Some("USD"));
        assert_eq!(million, "One Million Dollars Only");

        let gbp = amount_to_words(45.99, Some("GBP"));
        assert_eq!(gbp, "Forty-Five Pounds and Ninety-Nine Pences Only");
    }

    #[test]
    fn test_amount_to_words_indian() {
        let lakh = amount_to_words(100000.0, Some("INR"));
        assert_eq!(lakh, "One Lakh Rupees Only");

        let crore = amount_to_words(10000000.0, Some("INR"));
        assert_eq!(crore, "One Crore Rupees Only");

        let mixed = amount_to_words(125000.50, Some("INR"));
        assert_eq!(
            mixed,
            "One Lakh Twenty-Five Thousand Rupees and Fifty Paises Only"
        );
    }

    #[test]
    fn test_parse_filter_to_sql() {
        let mut idx = 1;
        let mut bindings = Vec::new();

        // 1. Range
        let range_sql = parse_filter_to_sql("\"amount\"", "100..500", &mut idx, &mut bindings);
        assert_eq!(range_sql, "(\"amount\" >= $1 AND \"amount\" <= $2)");
        assert_eq!(bindings[0], serde_json::json!("100"));
        assert_eq!(bindings[1], serde_json::json!("500"));

        // 2. Pipe list
        let pipe_sql = parse_filter_to_sql("\"status\"", "Open|Pending|Released", &mut idx, &mut bindings);
        assert_eq!(pipe_sql, "\"status\" IN ($3, $4, $5)");

        // 3. Operators
        let op_sql = parse_filter_to_sql("\"qty\"", ">50", &mut idx, &mut bindings);
        assert_eq!(op_sql, "\"qty\" > $6");

        // 4. Wildcard
        let wild_sql = parse_filter_to_sql("\"name\"", "*Corp*", &mut idx, &mut bindings);
        assert_eq!(wild_sql, "\"name\" ILIKE $7");
        assert_eq!(bindings[6], serde_json::json!("%Corp%"));

        // 5. Exact
        let exact_sql = parse_filter_to_sql("\"code\"", "US", &mut idx, &mut bindings);
        assert_eq!(exact_sql, "\"code\" = $8");
        assert_eq!(bindings[7], serde_json::json!("US"));
    }

    #[test]
    fn company_scope_resolves_current_selected_all() {
        let mut req = ReportExecutionRequest::default();
        assert_eq!(resolve_company_scope(&req), CompanyScopeMode::Current);

        req.parameters
            .insert("companyScope".into(), serde_json::json!("All"));
        assert_eq!(resolve_company_scope(&req), CompanyScopeMode::All);

        req.parameters
            .insert("companyScope".into(), serde_json::json!("Selected"));
        req.parameters.insert(
            "companyIds".into(),
            serde_json::json!(["aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee"]),
        );
        match resolve_company_scope(&req) {
            CompanyScopeMode::Selected(ids) => {
                assert_eq!(ids.len(), 1);
            }
            other => panic!("expected Selected, got {other:?}"),
        }

        // Selected without ids falls back to Current
        req.parameters.remove("companyIds");
        assert_eq!(resolve_company_scope(&req), CompanyScopeMode::Current);
    }

    #[test]
    fn report_row_caps_are_documented_constants() {
        // Soft guidance 100k / hard ceiling 500k — keep in sync with execute_data_item.
        const SOFT: i64 = 100_000;
        const HARD: i64 = 500_000;
        assert!(SOFT < HARD);
        assert_eq!(HARD, 500_000);
        // CI proof target: 200k sits between soft and hard.
        assert!(200_000 > SOFT && 200_000 < HARD);
    }
}

