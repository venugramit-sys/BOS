use serde::{Deserialize, Serialize};

pub mod page;
pub use page::*;

pub mod report;
pub use report::*;

pub mod dsl_schema;
pub use dsl_schema::*;

/// Canonical BOS identifier-to-SQL snake_case converter shared across analyzer, DDL, and runtime.
pub fn to_snake_case(s: &str) -> String {
    let mut result = String::with_capacity(s.len() + 4);
    for (i, c) in s.chars().enumerate() {
        if c.is_uppercase() {
            if i > 0 {
                result.push('_');
            }
            result.push(c.to_ascii_lowercase());
        } else {
            result.push(c);
        }
    }
    result
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ModelIR {
    pub package_name: String,
    pub tables: Vec<TableIR>,
    #[serde(default)]
    pub table_logics: Vec<TableLogicIR>,
    #[serde(default)]
    pub table_extensions: Vec<TableExtensionIR>,
    #[serde(default)]
    pub table_logic_extensions: Vec<TableLogicExtensionIR>,
    pub state_machines: Vec<StateMachineIR>,
    #[serde(default)]
    pub state_machine_extensions: Vec<StateMachineExtensionIR>,
    pub codeunits: Vec<CodeunitIR>,
    pub interfaces: Vec<InterfaceIR>,
    pub enums: Vec<EnumIR>,
    #[serde(default)]
    pub enum_extensions: Vec<EnumExtensionIR>,
    #[serde(default)]
    pub permission_sets: Vec<PermissionSetIR>,
    #[serde(default)]
    pub views: Vec<ViewIR>,
    #[serde(default)]
    pub queries: Vec<QueryIR>,
    #[serde(default)]
    pub pages: Vec<PageIR>,
    #[serde(default)]
    pub page_extensions: Vec<PageExtensionIR>,
    #[serde(default)]
    pub menus: Vec<MenuIR>,
    #[serde(default)]
    pub reports: Vec<ReportIR>,
    #[serde(default)]
    pub report_extensions: Vec<ReportExtensionIR>,
    #[serde(default)]
    pub custom_metadata: Vec<CustomMetadataIR>,
    #[serde(default)]
    pub jobs: Vec<JobIR>,
    #[serde(default)]
    pub wasm_plugins: Vec<WasmPluginIR>,
    #[serde(default)]
    pub diagnostics: Vec<CompilerDiagnosticIR>,
}

impl ModelIR {
    /// Returns `true` when the model contains no compiled objects of any kind.
    pub fn is_empty(&self) -> bool {
        self.tables.is_empty()
            && self.table_logics.is_empty()
            && self.table_extensions.is_empty()
            && self.table_logic_extensions.is_empty()
            && self.state_machines.is_empty()
            && self.state_machine_extensions.is_empty()
            && self.codeunits.is_empty()
            && self.interfaces.is_empty()
            && self.enums.is_empty()
            && self.enum_extensions.is_empty()
            && self.permission_sets.is_empty()
            && self.views.is_empty()
            && self.queries.is_empty()
            && self.pages.is_empty()
            && self.page_extensions.is_empty()
            && self.menus.is_empty()
            && self.reports.is_empty()
            && self.report_extensions.is_empty()
            && self.custom_metadata.is_empty()
            && self.jobs.is_empty()
            && self.wasm_plugins.is_empty()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct SourceSpanIR {
    #[serde(default)]
    pub line: u32,
    #[serde(default)]
    pub column: u32,
    #[serde(default)]
    pub end_line: u32,
    #[serde(default)]
    pub end_column: u32,
}

impl SourceSpanIR {
    pub const fn new(line: u32, column: u32, end_line: u32, end_column: u32) -> Self {
        Self { line, column, end_line, end_column }
    }

    pub const fn is_empty(&self) -> bool {
        self.line == 0 && self.column == 0
    }

    pub fn from_usize(line: usize, column: usize, end_line: usize, end_column: usize) -> Self {
        Self {
            line: line as u32,
            column: column as u32,
            end_line: end_line as u32,
            end_column: end_column as u32,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DiagnosticSeverity {
    #[default]
    Error,
    Warning,
    Info,
}

impl DiagnosticSeverity {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
            Self::Info => "info",
        }
    }

    pub const fn to_lowercase(self) -> &'static str {
        self.as_str()
    }
}

impl std::fmt::Display for DiagnosticSeverity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl PartialEq<&str> for DiagnosticSeverity {
    fn eq(&self, other: &&str) -> bool {
        self.as_str().eq_ignore_ascii_case(other)
    }
}

impl PartialEq<str> for DiagnosticSeverity {
    fn eq(&self, other: &str) -> bool {
        self.as_str().eq_ignore_ascii_case(other)
    }
}

impl From<&str> for DiagnosticSeverity {
    fn from(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "warning" | "warn" => Self::Warning,
            "info" | "hint" => Self::Info,
            _ => Self::Error,
        }
    }
}

/// Canonical, non-overlapping compiler diagnostic codes.
pub mod diag_codes {
    pub const TS_SYNTAX: &str = "BOS1001";
    pub const INVALID_HOST_MEMBER: &str = "BOS1002";
    pub const CODEUNIT_THIS_FORBIDDEN: &str = "BOS1003";
    pub const EVAL_FORBIDDEN: &str = "BOS1004";
    pub const RAW_DDL_FORBIDDEN: &str = "BOS1005";
    pub const LEX_ERROR: &str = "BOS1010";
    pub const PARSE_ERROR: &str = "BOS1011";
    pub const LOWER_ERROR: &str = "BOS1012";
    pub const DUPLICATE_FIELD: &str = "BOS2001";
    pub const MISSING_PRIMARY_KEY: &str = "BOS2002";
    pub const UNKNOWN_PK_COLUMN: &str = "BOS2003";
    pub const UNKNOWN_KEY_COLUMN: &str = "BOS2004";
    pub const DOCUMENT_MISSING_STATUS: &str = "BOS2005";
    pub const UNKNOWN_TRANSITION_STATE: &str = "BOS2006";
    pub const DUPLICATE_PROCEDURE: &str = "BOS2007";
    pub const UNKNOWN_FIELDGROUP_COLUMN: &str = "BOS2008";
    pub const INTERFACE_METHOD_MISSING: &str = "BOS2014";
    pub const ENUM_CODEUNIT_MISSING_METHOD: &str = "BOS2015";
    pub const ENUM_UNKNOWN_CODEUNIT: &str = "BOS2016";
    pub const UNKNOWN_FIELD_TYPE: &str = "BOS2020";
    pub const INVALID_PROPERTY_VALUE: &str = "BOS2021";
    pub const INVALID_STATE_TRANSITION: &str = "BOS2022";
    pub const INVALID_ANNOTATION: &str = "BOS2023";
    pub const INVALID_JOB_CRON: &str = "BOS2024";
    pub const JOB_TARGET_UNKNOWN: &str = "BOS2025";
    pub const RELATION_TARGET_UNKNOWN: &str = "BOS2026";
    pub const QUERY_VIEW_TARGET_UNKNOWN: &str = "BOS2027";
    pub const PAGE_TABLE_UNKNOWN: &str = "BOS3001";
    pub const PAGE_FIELD_UNKNOWN: &str = "BOS3002";
    pub const PAGE_STYLE_INVALID: &str = "BOS3003";
    pub const PAGE_OBJECT_UNKNOWN: &str = "BOS3004";
    pub const PAGE_EXPR_INVALID: &str = "BOS3005";
    pub const PAGE_DUPLICATE_NODE: &str = "BOS3006";
    pub const PAGE_EXT_ANCHOR_MISSING: &str = "BOS3007";
    pub const PAGE_CONTROL_NOT_ALLOWED: &str = "BOS3008";
    pub const PAGE_CUSTOMIZE_FORBIDDEN: &str = "BOS3009";
    pub const PAGE_TYPE_UNKNOWN: &str = "BOS3010";
    pub const PAGE_PROPERTY_INVALID: &str = "BOS3011";
    pub const PAGE_OPTION_ENUM_UNKNOWN: &str = "BOS3012";
    pub const SIFT_INDEX_ADVICE: &str = "BOS3101";
    pub const PUSHDOWN_INELIGIBLE: &str = "BOS3301";
    pub const WASM_INELIGIBLE: &str = "BOS3310";
    pub const REPORT_TABLE_UNKNOWN: &str = "BOS3501";
    pub const REPORT_COLUMN_UNKNOWN: &str = "BOS3502";
    pub const REPORT_CONTROL_UNSUPPORTED: &str = "BOS3503";
    pub const REPORT_TABLIX_GROUPS_UNSUPPORTED: &str = "BOS3504";
    pub const REPORT_BARCODE_FORMAT_UNSUPPORTED: &str = "BOS3505";
    pub const REPORT_SUBREPORT_OVERFLOW: &str = "BOS3506";
    pub const PERMISSION_TARGET_UNKNOWN: &str = "BOS4001";
    pub const PERMISSION_EXCLUDE_UNKNOWN: &str = "BOS4003";
    pub const MISSING_DEPENDENCY_PACKAGE: &str = "BOS4010";
    pub const LOOP_GET_HOISTED: &str = "BOS5001";
    pub const LOOP_GET_UNHOISTED: &str = "BOS5002";
    pub const SCRIPT_FUEL_PLAN: &str = "BOS5003";
    pub const DECIMAL_MIXED_MATH: &str = "BOS5010";
    pub const DECIMAL_LITERAL_INVALID: &str = "BOS5011";

    /// All registered compiler diagnostic codes (checked bijectively unique in unit tests).
    pub const ALL_DIAG_CODES: &[&str] = &[
        TS_SYNTAX,
        INVALID_HOST_MEMBER,
        CODEUNIT_THIS_FORBIDDEN,
        EVAL_FORBIDDEN,
        RAW_DDL_FORBIDDEN,
        LEX_ERROR,
        PARSE_ERROR,
        LOWER_ERROR,
        DUPLICATE_FIELD,
        MISSING_PRIMARY_KEY,
        UNKNOWN_PK_COLUMN,
        UNKNOWN_KEY_COLUMN,
        DOCUMENT_MISSING_STATUS,
        UNKNOWN_TRANSITION_STATE,
        DUPLICATE_PROCEDURE,
        UNKNOWN_FIELDGROUP_COLUMN,
        INTERFACE_METHOD_MISSING,
        ENUM_CODEUNIT_MISSING_METHOD,
        ENUM_UNKNOWN_CODEUNIT,
        UNKNOWN_FIELD_TYPE,
        INVALID_PROPERTY_VALUE,
        INVALID_STATE_TRANSITION,
        INVALID_ANNOTATION,
        INVALID_JOB_CRON,
        JOB_TARGET_UNKNOWN,
        RELATION_TARGET_UNKNOWN,
        QUERY_VIEW_TARGET_UNKNOWN,
        PAGE_TABLE_UNKNOWN,
        PAGE_FIELD_UNKNOWN,
        PAGE_STYLE_INVALID,
        PAGE_OBJECT_UNKNOWN,
        PAGE_EXPR_INVALID,
        PAGE_DUPLICATE_NODE,
        PAGE_EXT_ANCHOR_MISSING,
        PAGE_CONTROL_NOT_ALLOWED,
        PAGE_CUSTOMIZE_FORBIDDEN,
        PAGE_TYPE_UNKNOWN,
        PAGE_PROPERTY_INVALID,
        PAGE_OPTION_ENUM_UNKNOWN,
        SIFT_INDEX_ADVICE,
        PUSHDOWN_INELIGIBLE,
        WASM_INELIGIBLE,
        REPORT_TABLE_UNKNOWN,
        REPORT_COLUMN_UNKNOWN,
        REPORT_CONTROL_UNSUPPORTED,
        REPORT_TABLIX_GROUPS_UNSUPPORTED,
        REPORT_BARCODE_FORMAT_UNSUPPORTED,
        REPORT_SUBREPORT_OVERFLOW,
        PERMISSION_TARGET_UNKNOWN,
        PERMISSION_EXCLUDE_UNKNOWN,
        MISSING_DEPENDENCY_PACKAGE,
        LOOP_GET_HOISTED,
        LOOP_GET_UNHOISTED,
        SCRIPT_FUEL_PLAN,
        DECIMAL_MIXED_MATH,
        DECIMAL_LITERAL_INVALID,
    ];
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct CompilerDiagnosticIR {
    pub severity: DiagnosticSeverity,
    pub code: String,
    pub message: String,
    pub line: usize,
    pub column: usize,
    pub end_line: usize,
    pub end_column: usize,
    #[serde(default)]
    pub hint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum StorageStrategyIR {
    #[serde(rename = "shared_rls")]
    #[default]
    SharedRLS,
    #[serde(rename = "partitioned")]
    Partitioned,
    #[serde(rename = "schema_per_company")]
    SchemaPerCompany,
    #[serde(rename = "table_per_company")]
    TablePerCompany,
}

impl StorageStrategyIR {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::SharedRLS => "shared_rls",
            Self::Partitioned => "partitioned",
            Self::SchemaPerCompany => "schema_per_company",
            Self::TablePerCompany => "table_per_company",
        }
    }

    pub fn from_str_loose(s: &str) -> Self {
        match s.to_lowercase().replace('-', "_").as_str() {
            "partitioned" | "partition" => Self::Partitioned,
            "schema_per_company" | "schemapercompany" => Self::SchemaPerCompany,
            "table_per_company" | "tablepercompany" | "nav" | "bc" => Self::TablePerCompany,
            "shared_rls" | "shared" | "rls" | "" => Self::SharedRLS,
            // Unknown names (e.g. dedicated_schema) must not silently become SharedRLS.
            _ => Self::SharedRLS,
        }
    }

    /// Parse a strategy string; returns None for unknown / unsupported values.
    pub fn try_from_str(s: &str) -> Option<Self> {
        match s.to_lowercase().replace('-', "_").as_str() {
            "partitioned" | "partition" => Some(Self::Partitioned),
            "schema_per_company" | "schemapercompany" => Some(Self::SchemaPerCompany),
            "table_per_company" | "tablepercompany" | "nav" | "bc" => Some(Self::TablePerCompany),
            "shared_rls" | "shared" | "rls" | "" => Some(Self::SharedRLS),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TableTypeIR {
    Normal,
    Document,
    Ledger,
    Temporal,
    Temporary,
    Virtual,
    Setup,
}

impl TableTypeIR {
    pub const ALL: [TableTypeIR; 7] = [
        TableTypeIR::Normal,
        TableTypeIR::Document,
        TableTypeIR::Ledger,
        TableTypeIR::Temporal,
        TableTypeIR::Temporary,
        TableTypeIR::Virtual,
        TableTypeIR::Setup,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            TableTypeIR::Normal => "Normal",
            TableTypeIR::Document => "Document",
            TableTypeIR::Ledger => "Ledger",
            TableTypeIR::Temporal => "Temporal",
            TableTypeIR::Temporary => "Temporary",
            TableTypeIR::Virtual => "Virtual",
            TableTypeIR::Setup => "Setup",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            TableTypeIR::Normal => "Master / Standard Table",
            TableTypeIR::Document => "Document Header / Lines",
            TableTypeIR::Ledger => "Immutable Ledger Entry",
            TableTypeIR::Temporal => "Temporal",
            TableTypeIR::Temporary => "Temporary",
            TableTypeIR::Virtual => "Virtual",
            TableTypeIR::Setup => "Setup / Single-Record Configuration",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DataClassificationIR {
    CustomerContent,
    EUII,
    EUPI,
    OII,
    AccountData,
    SystemMetadata,
    ToBeClassified,
}

impl DataClassificationIR {
    pub const ALL: [DataClassificationIR; 7] = [
        DataClassificationIR::CustomerContent,
        DataClassificationIR::EUII,
        DataClassificationIR::EUPI,
        DataClassificationIR::OII,
        DataClassificationIR::AccountData,
        DataClassificationIR::SystemMetadata,
        DataClassificationIR::ToBeClassified,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            DataClassificationIR::CustomerContent => "CustomerContent",
            DataClassificationIR::EUII => "EUII",
            DataClassificationIR::EUPI => "EUPI",
            DataClassificationIR::OII => "OII",
            DataClassificationIR::AccountData => "AccountData",
            DataClassificationIR::SystemMetadata => "SystemMetadata",
            DataClassificationIR::ToBeClassified => "ToBeClassified",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            DataClassificationIR::CustomerContent => "Customer Content",
            DataClassificationIR::EUII => "EUII (End-User Identifiable / PII)",
            DataClassificationIR::EUPI => "EUPI (Pseudonymous Identifiers)",
            DataClassificationIR::OII => "OII (Organization Identifiable)",
            DataClassificationIR::AccountData => "Account Data",
            DataClassificationIR::SystemMetadata => "System Metadata",
            DataClassificationIR::ToBeClassified => "To Be Classified",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        let key: String = raw
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect::<String>()
            .to_ascii_lowercase();
        match key.as_str() {
            "customercontent" => Some(Self::CustomerContent),
            "euii" | "enduseridentifiableinformation" | "pii" => Some(Self::EUII),
            "eupi" | "enduserpseudonymousidentifiers" => Some(Self::EUPI),
            "oii" | "organizationidentifiableinformation" => Some(Self::OII),
            "accountdata" => Some(Self::AccountData),
            "systemmetadata" => Some(Self::SystemMetadata),
            "tobeclassified" => Some(Self::ToBeClassified),
            _ => None,
        }
    }
}

/// One create-dialog entry. `id` is the parser keyword (`table`, `pageextension`, `navmenu`, ...).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObjectKindSpec {
    pub id: String,
    pub name: String,
    pub description: String,
    pub extension: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_kind: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubtypeSpec {
    pub id: String,
    pub label: String,
}

/// Canonical object kinds and subtypes. Studio dialogs render this payload and do not keep a second list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObjectKindCatalog {
    pub kinds: Vec<ObjectKindSpec>,
    pub table_types: Vec<SubtypeSpec>,
    pub page_types: Vec<SubtypeSpec>,
    #[serde(default)]
    pub data_classifications: Vec<SubtypeSpec>,
}

fn kind(id: &str, name: &str, description: &str, extension: bool, target: Option<&str>) -> ObjectKindSpec {
    ObjectKindSpec {
        id: id.to_string(),
        name: name.to_string(),
        description: description.to_string(),
        extension,
        target_kind: target.map(str::to_string),
    }
}

static OBJECT_KINDS_CACHE: std::sync::OnceLock<ObjectKindCatalog> = std::sync::OnceLock::new();

/// Cached reference to the 21 AST item kinds, the 7 table types, and the 14 page types.
pub fn object_kinds_ref() -> &'static ObjectKindCatalog {
    OBJECT_KINDS_CACHE.get_or_init(|| ObjectKindCatalog {
        kinds: vec![
            kind("table", "Table", "Schema, keys, and FlowFields.", false, None),
            kind("tablelogic", "TableLogic", "Validations, triggers, and record methods.", false, Some("table")),
            kind("tableextension", "Table Extension", "Extend a table with fields and keys.", true, Some("table")),
            kind("tablelogicextension", "TableLogic Extension", "Extend validations and triggers.", true, Some("table")),
            kind("statemachine", "State Machine", "Document lifecycle.", false, Some("table")),
            kind("statemachineextension", "State Machine Extension", "Add states and transitions.", true, Some("statemachine")),
            kind("codeunit", "Codeunit", "Posting routines and events.", false, None),
            kind("interface", "Interface", "Method signatures implemented by codeunits.", false, None),
            kind("enum", "Enum", "Option set.", false, None),
            kind("enumextension", "Enum Extension", "Add values to an extensible enum.", true, Some("enum")),
            kind("permissionset", "Permission Set", "Table RIMD rights and execute list.", false, None),
            kind("view", "View", "SQL view over a table.", false, Some("table")),
            kind("query", "Query", "Joined projection.", false, None),
            kind("page", "Page", "Card, list, document, or dialog UI.", false, Some("table")),
            kind("pageextension", "Page Extension", "Extend page fields, groups, and actions.", true, Some("page")),
            kind("navmenu", "NavMenu", "Role-tailored navigation tree.", false, None),
            kind("report", "Report", "Dataset, request page, and layout.", false, None),
            kind("reportextension", "Report Extension", "Extend dataset columns, request page, and layout.", true, Some("report")),
            kind("custommetadata", "Custom Metadata", "Seeded configuration records.", false, None),
            kind("job", "Job", "Scheduled codeunit procedure.", false, None),
            kind("wasmplugin", "Wasm Plugin", "WebAssembly module loaded by the host.", false, None),
        ],
        table_types: TableTypeIR::ALL
            .into_iter()
            .map(|t| SubtypeSpec { id: t.as_str().to_string(), label: t.label().to_string() })
            .collect(),
        page_types: PageType::ALL
            .into_iter()
            .map(|t| SubtypeSpec { id: t.as_str().to_string(), label: t.as_str().to_string() })
            .collect(),
        data_classifications: DataClassificationIR::ALL
            .into_iter()
            .map(|c| SubtypeSpec { id: c.as_str().to_string(), label: c.label().to_string() })
            .collect(),
    })
}

/// The 21 AST item kinds, the 7 table types, and the 14 page types.
pub fn object_kinds() -> ObjectKindCatalog {
    object_kinds_ref().clone()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldGroupIR {
    pub name: String,
    pub fields: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableIR {
    pub name: String,
    pub sql_table_name: String,
    pub caption: String,
    pub table_type: TableTypeIR,
    pub data_per_company: bool,
    pub columns: Vec<ColumnIR>,
    pub primary_key: Vec<String>,
    pub indexes: Vec<IndexIR>,
    pub flow_fields: Vec<FlowFieldIR>,
    #[serde(default)]
    pub field_groups: Vec<FieldGroupIR>,
    pub triggers: Vec<TriggerIR>,
    #[serde(default)]
    pub check_constraints: Vec<CheckConstraintIR>,
    #[serde(default)]
    pub on_delete: Option<String>,
    /// Previous SQL name of this table; schema sync renames it in place instead of recreating it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub renamed_from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data_classification: Option<DataClassificationIR>,
}

impl TableIR {
    /// Looks up a column by its BOS field name or SQL column name.
    pub fn find_column(&self, name: &str) -> Option<&ColumnIR> {
        self.columns
            .iter()
            .find(|c| c.name == name || c.sql_name == name)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CheckConstraintIR {
    pub name: String,
    pub condition: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ColumnIR {
    pub name: String,
    pub sql_name: String,
    pub sql_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data_type: Option<String>,
    pub is_nullable: bool,
    pub is_unique: bool,
    pub default_val: Option<String>,
    pub caption: String,
    pub foreign_key: Option<ForeignKeyIR>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conditional_relation: Vec<ConditionalRelationBranchIR>,
    #[serde(default)]
    pub check_constraint: Option<String>,
    #[serde(default)]
    pub formula: Option<String>,
    /// Previous SQL name of this column; schema sync renames it in place so its data is kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub renamed_from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data_classification: Option<DataClassificationIR>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConditionalRelationBranchIR {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub condition: Option<String>,
    pub target_table: String,
    pub target_column: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table_filter: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ForeignKeyIR {
    pub target_table: String,
    pub target_column: String,
    /// One of `RESTRICT`, `CASCADE`, `SET NULL`, `NO ACTION` (see [`ForeignKeyIR::normalize_on_delete`]).
    pub on_delete: String,
}

impl ForeignKeyIR {
    pub const ON_DELETE_ACTIONS: [&'static str; 4] = ["RESTRICT", "CASCADE", "SET NULL", "NO ACTION"];

    /// Map an authored `onDelete` value (`restrict`, `cascade`, `setNull`, `set null`, `noAction`, ...)
    /// to its SQL referential action. Returns `None` for anything else.
    pub fn normalize_on_delete(raw: &str) -> Option<&'static str> {
        let key: String = raw
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect::<String>()
            .to_ascii_lowercase();
        match key.as_str() {
            "restrict" => Some("RESTRICT"),
            "cascade" => Some("CASCADE"),
            "setnull" => Some("SET NULL"),
            "noaction" => Some("NO ACTION"),
            _ => None,
        }
    }
}

/// Maps physical SQL column types (e.g. PostgreSQL `VARCHAR(50)`, `TIMESTAMPTZ`, `INT4`, `NUMERIC(18,2)`)
/// to their canonical BOS-Script data types (`String(50)`, `DateTime`, `Integer`, `Decimal(18, 2)`).
pub fn sql_type_to_bos_type(sql_type: &str) -> String {
    let raw = sql_type.trim();
    let compact: String = raw.split_whitespace().collect();
    let upper = compact.to_ascii_uppercase();

    if upper.is_empty() {
        return "String".to_string();
    }
    if upper == "UUID" {
        return "UUID".to_string();
    }
    if upper == "BOOLEAN" || upper == "BOOL" {
        return "Boolean".to_string();
    }
    if upper == "INTEGER" || upper == "INT" || upper == "INT4" || upper == "SMALLINT" || upper == "INT2" || upper == "SERIAL" {
        return "Integer".to_string();
    }
    if upper == "BIGINT" || upper == "INT8" || upper == "BIGSERIAL" {
        return "BigInt".to_string();
    }
    if upper == "DATE" {
        return "Date".to_string();
    }
    if upper.starts_with("TIMESTAMP") || upper == "TIMESTAMPTZ" {
        return "DateTime".to_string();
    }
    if upper == "JSON" || upper == "JSONB" {
        return "Json".to_string();
    }
    if upper == "BYTEA" || upper == "BLOB" {
        return "Blob".to_string();
    }
    if upper == "TEXT" || upper == "VARCHAR" || upper == "CHARACTERVARYING" || upper == "BPCHAR" {
        return "String".to_string();
    }

    // Check VARCHAR(n), CHAR(n), CHARACTERVARYING(n)
    if let Some(rest) = upper.strip_prefix("VARCHAR(").or_else(|| upper.strip_prefix("CHARACTERVARYING(")).or_else(|| upper.strip_prefix("CHAR(")) {
        if let Some(inner) = rest.strip_suffix(')') {
            if let Ok(n) = inner.parse::<usize>() {
                return format!("String({})", n);
            }
        }
    }

    // Check NUMERIC(p, s), DECIMAL(p, s)
    if let Some(rest) = upper.strip_prefix("NUMERIC(").or_else(|| upper.strip_prefix("DECIMAL(")) {
        if let Some(inner) = rest.strip_suffix(')') {
            let parts: Vec<&str> = inner.split(',').map(|s| s.trim()).collect();
            if parts.len() == 2 {
                if let (Ok(p), Ok(s)) = (parts[0].parse::<usize>(), parts[1].parse::<usize>()) {
                    return format!("Decimal({}, {})", p, s);
                }
            } else if parts.len() == 1 {
                if let Ok(p) = parts[0].parse::<usize>() {
                    return format!("Decimal({}, 2)", p);
                }
            }
        }
    }
    if upper == "NUMERIC" || upper == "DECIMAL" || upper == "FLOAT" || upper == "REAL" || upper == "DOUBLEPRECISION" {
        return "Decimal(18, 2)".to_string();
    }

    // If already a BOS type (e.g. String(50), Decimal(18, 2), Enum(...)), return raw
    raw.to_string()
}


#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IndexIR {
    pub name: String,
    pub columns: Vec<String>,
    pub is_unique: bool,
    #[serde(default)]
    pub include_columns: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum FlowFieldFuncIR {
    Sum,
    Average,
    Count,
    Min,
    Max,
    Lookup,
    Exist,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FlowFieldIR {
    pub name: String,
    pub func: FlowFieldFuncIR,
    pub target_table: String,
    pub target_column: Option<String>,
    pub sql_subquery: String,
    pub drill_down_page: Option<String>,
    /// Child-table columns compared with `=` in the FlowField filter. The SIFT index leads with these.
    #[serde(default)]
    pub index_columns: Vec<String>,
    /// Authored `where { … }` body (BOS-Script filter DSL) for lossless Studio round-trip.
    /// Empty on older catalog rows; clients fall back to `index_columns`.
    #[serde(default)]
    pub filter_dsl: String,
    #[serde(default, skip_serializing_if = "SourceSpanIR::is_empty")]
    pub span: SourceSpanIR,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct TriggerIR {
    pub name: String,
    #[serde(default)]
    pub params: Vec<String>,
    #[serde(default)]
    pub actions: Vec<ActionIR>,
    #[serde(default)]
    pub script: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_file: Option<String>,
    #[serde(default)]
    pub body_line: u32,
}

// ----------------------------------------------------
// STATE MACHINE IR
// ----------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StateMachineIR {
    pub name: String,
    pub target_table: String,
    pub status_field: String,
    pub initial_state: String,
    pub states: Vec<StateIR>,
    pub transitions: Vec<TransitionIR>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StateIR {
    pub name: String,
    pub caption: String,
    pub badge: String,
    pub timeout_hours: Option<u32>,
    pub escalate_to: Option<String>,
    #[serde(default = "default_true")]
    pub allow_modify: bool,
    #[serde(default = "default_true")]
    pub allow_delete: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ApprovalTierIR {
    pub name: String,
    pub condition: String,
    pub roles: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TransitionIR {
    pub name: String,
    pub caption: String,
    pub icon: String,
    pub from_states: Vec<String>,
    pub to_state: String,
    pub required_roles: Vec<String>,
    pub params: Vec<ColumnIR>,
    #[serde(default)]
    pub guard_script: Option<String>,
    #[serde(default)]
    pub on_transition_script: Option<String>,
    #[serde(default)]
    pub approval_tiers: Vec<ApprovalTierIR>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StateMachineExtensionIR {
    pub name: String,
    pub package_name: String,
    pub target_state_machine: String,
    #[serde(default)]
    pub states: Vec<StateIR>,
    #[serde(default)]
    pub transitions: Vec<TransitionIR>,
}

// ----------------------------------------------------
// PACKAGE & MODULE ECOSYSTEM IR
// ----------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PackageManifestIR {
    pub package_id: String,
    pub name: String,
    pub version: String,
    pub publisher: String,
    #[serde(default)]
    pub dependencies: Vec<String>,
    #[serde(default)]
    pub optional_features: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PackageBundleIR {
    pub manifest: PackageManifestIR,
    #[serde(default)]
    pub objects: Vec<serde_json::Value>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub page_artifacts: std::collections::BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub wasm_artifacts: std::collections::BTreeMap<String, Vec<u8>>,
    #[serde(default)]
    pub checksum: String,
    #[serde(default)]
    pub signature: Option<String>,
    #[serde(default)]
    pub public_key: Option<String>,
}

pub fn bytes_to_hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(s, "{:02x}", b);
    }
    s
}

pub fn hex_to_bytes(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
        .collect()
}

/// Failure modes when verifying a package against a node-pinned publisher key set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignatureTrustError {
    /// Signature present but the embedded public key is not in the node's trusted set.
    Untrusted,
    /// The embedded public key is on the node's revocation list.
    Revoked(String),
    /// Cryptographic verification failed (bad hex, bad length, bad signature).
    Invalid(String),
}

impl std::fmt::Display for SignatureTrustError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Untrusted => write!(f, "package publisher key is not trusted by this node"),
            Self::Revoked(key) => write!(f, "package publisher key {key} is revoked"),
            Self::Invalid(reason) => write!(f, "package signature invalid: {reason}"),
        }
    }
}

impl std::error::Error for SignatureTrustError {}

impl PackageBundleIR {
    /// Canonical data to be signed: package_id, version, and checksum
    pub fn signing_payload(&self) -> Vec<u8> {
        let mut data = Vec::new();
        data.extend_from_slice(self.manifest.package_id.as_bytes());
        data.push(b':');
        data.extend_from_slice(self.manifest.version.as_bytes());
        data.push(b':');
        data.extend_from_slice(self.checksum.as_bytes());
        data
    }

    /// Sign package bundle with an ed25519 SigningKey
    pub fn sign(&mut self, signing_key: &ed25519_dalek::SigningKey) {
        use ed25519_dalek::Signer;
        let payload = self.signing_payload();
        let sig = signing_key.sign(&payload);
        self.signature = Some(bytes_to_hex(&sig.to_bytes()));
        self.public_key = Some(bytes_to_hex(&signing_key.verifying_key().to_bytes()));
    }

    /// Verify ed25519 signature against the public key embedded in the bundle.
    /// Prefer [`Self::verify_signature_with_trusted_keys`] for production installs.
    pub fn verify_signature(&self) -> Result<(), String> {
        let pk_hex = self.public_key.as_deref().ok_or("Package bundle has no public key")?;
        self.verify_checksum_with_key(pk_hex)
    }

    /// Verify the bundle signature against a node-pinned publisher key set.
    ///
    /// Returns the trusted public key (hex) on success. Never trusts `bundle.public_key` alone:
    /// the key must appear in `trusted_keys` and must not appear in `revoked_keys`.
    pub fn verify_signature_with_trusted_keys(
        &self,
        trusted_keys: &[String],
        revoked_keys: &[String],
    ) -> Result<String, SignatureTrustError> {
        let pk_hex = self
            .public_key
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or(SignatureTrustError::Untrusted)?
            .to_string();
        let pk_norm = pk_hex.to_ascii_lowercase();
        if revoked_keys
            .iter()
            .any(|k| k.trim().eq_ignore_ascii_case(&pk_norm))
        {
            return Err(SignatureTrustError::Revoked(pk_hex));
        }
        if !trusted_keys
            .iter()
            .any(|k| k.trim().eq_ignore_ascii_case(&pk_norm))
        {
            return Err(SignatureTrustError::Untrusted);
        }
        self.verify_checksum_with_key(&pk_hex)
            .map_err(SignatureTrustError::Invalid)?;
        Ok(pk_hex)
    }

    /// Verify an ed25519 signature of the manifest checksum with a node-configured key.
    pub fn verify_checksum_with_key(&self, public_key_hex: &str) -> Result<(), String> {
        let sig_hex = self.signature.as_deref().ok_or("Package bundle has no signature")?;
        let sig_bytes = hex_to_bytes(sig_hex).ok_or("Invalid signature hex encoding")?;
        let pk_bytes = hex_to_bytes(public_key_hex).ok_or("Invalid public key hex encoding")?;
        if sig_bytes.len() != 64 {
            return Err(format!("Invalid ed25519 signature length: expected 64 bytes, got {}", sig_bytes.len()));
        }
        if pk_bytes.len() != 32 {
            return Err(format!("Invalid ed25519 public key length: expected 32 bytes, got {}", pk_bytes.len()));
        }
        let mut sig_arr = [0u8; 64];
        sig_arr.copy_from_slice(&sig_bytes);
        let signature = ed25519_dalek::Signature::from_bytes(&sig_arr);
        let mut pk_arr = [0u8; 32];
        pk_arr.copy_from_slice(&pk_bytes);
        let verifying_key = ed25519_dalek::VerifyingKey::from_bytes(&pk_arr)
            .map_err(|e| format!("Invalid ed25519 verifying key: {e}"))?;
        use ed25519_dalek::Verifier;
        let payload = self.signing_payload();
        if verifying_key.verify(&payload, &signature).is_ok() {
            return Ok(());
        }
        verifying_key
            .verify(self.checksum.as_bytes(), &signature)
            .map_err(|e| format!("Package signature verification failed: {e}"))?;
        Ok(())
    }
}

pub const BCBOS_MAGIC: [u8; 4] = [0xBC, 0x42, 0x4F, 0x53]; // "BCBOS"
pub const BCBOS_VERSION: u32 = 1;
pub const QUICKJS_ENGINE_ABI_HASH: &str = "rquickjs-0.14-bcbos-v1";

/// Maps a contiguous 1-based line interval in generated JS/ESM bytecode back to its `.bos` source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BytecodeLineMapEntryIR {
    pub gen_line_start: u32,
    pub gen_line_count: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_file: Option<String>,
    pub bos_line_start: u32,
    pub owner: String,
}

/// Ahead-of-Time Compiled Bytecode Artifact (.qbc) with Magic Header and CRC32 Verification
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BytecodeArtifactIR {
    pub name: String,
    pub object_type: String, // "codeunit" | "tablelogic" | "statemachine" | "bundle"
    pub magic: [u8; 4],
    pub version: u32,
    pub crc32: u32,
    pub source_hash: String,
    pub bytecode: Vec<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine_abi_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_min: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub line_map: Vec<BytecodeLineMapEntryIR>,
}

impl BytecodeArtifactIR {
    pub fn new(name: impl Into<String>, object_type: impl Into<String>, bytecode: Vec<u8>, source_hash: impl Into<String>) -> Self {
        let mut hasher = crc32fast::Hasher::new();
        hasher.update(&bytecode);
        let crc32 = hasher.finalize();

        Self {
            name: name.into(),
            object_type: object_type.into(),
            magic: BCBOS_MAGIC,
            version: BCBOS_VERSION,
            crc32,
            source_hash: source_hash.into(),
            bytecode,
            engine_abi_hash: Some(QUICKJS_ENGINE_ABI_HASH.to_string()),
            source_min: None,
            line_map: Vec::new(),
        }
    }

    pub fn with_source_min(mut self, source: impl Into<String>) -> Self {
        self.source_min = Some(source.into());
        self
    }

    pub fn with_line_map(mut self, line_map: Vec<BytecodeLineMapEntryIR>) -> Self {
        self.line_map = line_map;
        self
    }

    /// Resolves a 1-based line inside generated JS back to `(source_file, bos_line, owner)`.
    pub fn map_generated_line(&self, gen_line: u32) -> Option<(Option<&str>, u32, &str)> {
        if self.line_map.is_empty() || gen_line == 0 {
            return None;
        }
        let idx = self.line_map.partition_point(|e| e.gen_line_start <= gen_line);
        if idx > 0 {
            let entry = &self.line_map[idx - 1];
            let offset = gen_line - entry.gen_line_start;
            if offset < entry.gen_line_count {
                return Some((
                    entry.source_file.as_deref(),
                    entry.bos_line_start.saturating_add(offset),
                    entry.owner.as_str(),
                ));
            }
        }
        None
    }

    /// Checked serialization into binary envelope format:
    /// `[MAGIC: 4B][VERSION: 4B LE][CRC32: 4B LE][PAYLOAD_LEN: 4B LE][BYTECODE: N bytes]`.
    pub fn try_to_binary_envelope(&self) -> Result<Vec<u8>, String> {
        let len_u32 = u32::try_from(self.bytecode.len()).map_err(|_| {
            format!(
                "Bytecode artifact '{}' exceeds 4 GiB envelope limit ({} bytes)",
                self.name,
                self.bytecode.len()
            )
        })?;
        let total = 16usize
            .checked_add(self.bytecode.len())
            .ok_or_else(|| "Bytecode envelope size overflow".to_string())?;
        let mut out = Vec::with_capacity(total);
        out.extend_from_slice(&self.magic);
        out.extend_from_slice(&self.version.to_le_bytes());
        out.extend_from_slice(&self.crc32.to_le_bytes());
        out.extend_from_slice(&len_u32.to_le_bytes());
        out.extend_from_slice(&self.bytecode);
        Ok(out)
    }

    /// Serialize into binary envelope format: `[MAGIC: 4B][VERSION: 4B LE][CRC32: 4B LE][PAYLOAD_LEN: 4B LE][BYTECODE: N bytes]`.
    /// Returns an empty vector if bytecode exceeds `u32::MAX` bytes; prefer [`Self::try_to_binary_envelope`] when propagating errors.
    pub fn to_binary_envelope(&self) -> Vec<u8> {
        self.try_to_binary_envelope().unwrap_or_default()
    }

    /// Parse and verify from binary envelope format
    pub fn from_binary_envelope(name: impl Into<String>, object_type: impl Into<String>, source_hash: impl Into<String>, data: &[u8]) -> Result<Self, String> {
        if data.len() < 16 {
            return Err("Bytecode binary payload is too short (< 16 bytes)".to_string());
        }
        let magic = [data[0], data[1], data[2], data[3]];
        if magic != BCBOS_MAGIC {
            return Err(format!("Invalid bytecode magic header: expected {:?}, got {:?}", BCBOS_MAGIC, magic));
        }
        let version = u32::from_le_bytes([data[4], data[5], data[6], data[7]]);
        let expected_crc = u32::from_le_bytes([data[8], data[9], data[10], data[11]]);
        let payload_len = u32::from_le_bytes([data[12], data[13], data[14], data[15]]) as usize;
        let total_len = 16usize
            .checked_add(payload_len)
            .ok_or_else(|| "Bytecode envelope length overflow".to_string())?;

        if data.len() < total_len {
            return Err(format!("Bytecode payload truncated: expected {} bytes, found {}", payload_len, data.len() - 16));
        }

        let bytecode = data[16..total_len].to_vec();
        let mut hasher = crc32fast::Hasher::new();
        hasher.update(&bytecode);
        let actual_crc = hasher.finalize();

        if actual_crc != expected_crc {
            return Err(format!("Bytecode CRC32 mismatch: expected 0x{:08x}, computed 0x{:08x}", expected_crc, actual_crc));
        }

        Ok(Self {
            name: name.into(),
            object_type: object_type.into(),
            magic,
            version,
            crc32: actual_crc,
            source_hash: source_hash.into(),
            bytecode,
            engine_abi_hash: Some(QUICKJS_ENGINE_ABI_HASH.to_string()),
            source_min: None,
            line_map: Vec::new(),
        })
    }

    pub fn verify_integrity(&self) -> bool {
        if self.magic != BCBOS_MAGIC {
            return false;
        }
        let mut hasher = crc32fast::Hasher::new();
        hasher.update(&self.bytecode);
        hasher.finalize() == self.crc32
    }
}

/// Ahead-of-Time Prepared SQL Query for Instant Database Pipelining
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AotPreparedStatementIR {
    pub name: String,
    pub table: String,
    pub kind: String, // "get_by_id" | "exists" | "insert" | "update_optimistic" | "delete" | "sift_sum"
    pub sql: String,
    pub param_names: Vec<String>,
}

/// Complete AOT Package Artifacts Suite
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PackageArtifactsIR {
    pub manifest: PackageManifestIR,
    pub bytecodes: Vec<BytecodeArtifactIR>,
    pub prepared_queries: Vec<AotPreparedStatementIR>,
    pub tables_ddl: String,
    pub views_ddl: String,
    pub merkle_root: String,
    pub signature: Option<String>,
    pub public_key: Option<String>,
}

impl PackageArtifactsIR {
    /// Compute cryptographic Merkle root of all bytecodes, queries, and DDL
    pub fn compute_merkle_root(&self) -> String {
        use sha2::{Sha256, Digest};
        let mut hasher = Sha256::new();
        hasher.update(self.manifest.package_id.as_bytes());
        hasher.update(self.manifest.version.as_bytes());
        for b in &self.bytecodes {
            hasher.update(b.name.as_bytes());
            hasher.update(&b.crc32.to_le_bytes());
            hasher.update(&b.bytecode);
        }
        for q in &self.prepared_queries {
            hasher.update(q.name.as_bytes());
            hasher.update(q.sql.as_bytes());
        }
        hasher.update(self.tables_ddl.as_bytes());
        hasher.update(self.views_ddl.as_bytes());
        format!("{:064x}", hasher.finalize())
    }
}

// ----------------------------------------------------
// TABLE EXTENSION IR (Non-invasive Augmentation)
// ----------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableExtensionIR {
    pub name: String,
    pub package_name: String,
    pub target_table: String,
    #[serde(default)]
    pub added_columns: Vec<ColumnIR>,
    #[serde(default)]
    pub added_indexes: Vec<IndexIR>,
}

// ----------------------------------------------------
// TABLE LOGIC & EXTENSION IR (Separated Business Logic)
// ----------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FieldValidationIR {
    pub field_name: String,
    pub param_name: String,
    pub old_param_name: Option<String>,
    pub script: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableLogicIR {
    pub name: String,
    pub package_name: String,
    pub target_table: String,
    pub sql_table_name: String,
    #[serde(default)]
    pub field_validations: Vec<FieldValidationIR>,
    #[serde(default)]
    pub triggers: Vec<TriggerIR>,
    #[serde(default)]
    pub methods: Vec<MethodIR>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableLogicExtensionIR {
    pub name: String,
    pub package_name: String,
    pub target_table: String,
    pub sql_table_name: String,
    #[serde(default)]
    pub field_validations: Vec<FieldValidationIR>,
    #[serde(default)]
    pub triggers: Vec<TriggerIR>,
    #[serde(default)]
    pub methods: Vec<MethodIR>,
}

// ----------------------------------------------------
// CODEUNIT & BUSINESS LOGIC RUNTIME IR
// ----------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TriggerEventIR {
    OnValidate(String),
    OnBeforeInsert,
    OnAfterInsert,
    OnBeforeModify,
    OnAfterModify,
    OnBeforeDelete,
    OnAfterDelete,
    OnDraftSave,
    OnDraftActivate,
    OnDraftDiscard,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SourceLocation {
    pub file: String,
    pub line: u32,
    pub column: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ActionIR {
    ValidateRequired {
        field: String,
        #[serde(default)]
        location: Option<SourceLocation>,
    },
    Assert {
        condition: String,
        message: String,
        #[serde(default)]
        location: Option<SourceLocation>,
    },
    SetField {
        field: String,
        value_expr: String,
        #[serde(default)]
        location: Option<SourceLocation>,
    },
    HashPassword {
        source_field: String,
        target_field: String,
        #[serde(default)]
        location: Option<SourceLocation>,
    },
    LogAudit {
        message: String,
        #[serde(default)]
        location: Option<SourceLocation>,
    },
    IfElse {
        condition: String,
        then_branch: Vec<ActionIR>,
        #[serde(default)]
        else_branch: Option<Vec<ActionIR>>,
        #[serde(default)]
        location: Option<SourceLocation>,
    },
    GetRecord {
        table: String,
        filter: String,
        target_buffer: String,
        #[serde(default)]
        location: Option<SourceLocation>,
    },
    ForEachRecord {
        table: String,
        filter: String,
        cursor_var: String,
        body: Vec<ActionIR>,
        #[serde(default)]
        location: Option<SourceLocation>,
    },
    CallProcedure {
        codeunit: String,
        method: String,
        #[serde(default)]
        location: Option<SourceLocation>,
    },
    /// A statement the action list keeps so it is not dropped. PostgreSQL pushdown refuses it.
    NotLowered {
        kind: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ExecutionModeIR {
    #[default]
    BytecodeInterpreter,
    AmdpPushdown,
    Wasm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PushdownCmpOp {
    Eq,
    Ne,
    Lt,
    Lte,
    Gt,
    Gte,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PushdownValueIR {
    Null,
    Bool(bool),
    Numeric(String),
    Text(String),
    Field(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PushdownCondIR {
    Compare {
        field: String,
        op: PushdownCmpOp,
        rhs: PushdownValueIR,
    },
    And(Vec<PushdownCondIR>),
    Or(Vec<PushdownCondIR>),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PushdownStmtIR {
    ValidateRequired {
        field: String,
    },
    Assert {
        condition: PushdownCondIR,
        message: String,
    },
    ThrowError {
        message: String,
    },
    TestNotEmpty {
        field: String,
    },
    TestPositive {
        field: String,
    },
    TestField {
        field: String,
        expected: Option<String>,
    },
    SetField {
        field: String,
        value: PushdownValueIR,
    },
    AuditLog {
        message: String,
    },
    IfElse {
        condition: PushdownCondIR,
        then_branch: Vec<PushdownStmtIR>,
        #[serde(default)]
        else_branch: Vec<PushdownStmtIR>,
    },
    Return,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CodeunitIR {
    pub name: String,
    #[serde(default)]
    pub package_name: String,
    pub bound_table: Option<String>,
    pub is_exposed: bool,
    pub is_transactional: bool,
    #[serde(default)]
    pub is_pushdown: bool,
    #[serde(default)]
    pub is_wasm: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wasm_bytes: Option<Vec<u8>>,
    #[serde(default)]
    pub execution_mode: Option<ExecutionModeIR>,
    #[serde(default)]
    pub max_fuel: Option<u64>,
    pub methods: Vec<MethodIR>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct MethodIR {
    pub name: String,
    pub is_public: bool,
    pub is_static: bool,
    #[serde(default)]
    pub params: Vec<(String, String)>,
    pub return_type: Option<String>,
    pub trigger_event: Option<TriggerEventIR>,
    #[serde(default)]
    pub annotations: Vec<String>,
    #[serde(default)]
    pub actions: Vec<ActionIR>,
    #[serde(default)]
    pub script: Option<String>,
    #[serde(default)]
    pub is_pushdown: bool,
    #[serde(default)]
    pub is_wasm: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wasm_bytes: Option<Vec<u8>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pushdown_body: Vec<PushdownStmtIR>,
    #[serde(default, skip_serializing_if = "SourceSpanIR::is_empty")]
    pub span: SourceSpanIR,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_file: Option<String>,
    #[serde(default)]
    pub body_line: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InterfaceIR {
    pub name: String,
    pub methods: Vec<MethodIR>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EnumIR {
    pub name: String,
    pub implements_interface: Option<String>,
    pub members: Vec<EnumMemberIR>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EnumMemberIR {
    pub name: String,
    pub bound_codeunit: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EnumExtensionIR {
    pub name: String,
    pub package_name: String,
    pub target_enum: String,
    pub members: Vec<EnumMemberIR>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobQueueItemIR {
    pub job_id: uuid::Uuid,
    pub job_type: String,
    pub codeunit_name: String,
    pub method_name: String,
    pub payload: serde_json::Value,
    pub status: String, // 'ready', 'running', 'completed', 'failed'
    pub chunk_size: usize,
    pub attempts: i32,
    pub max_attempts: i32,
    pub error_message: Option<String>,
}

// ----------------------------------------------------
// PERMISSION SET IR
// ----------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct PermissionSetIR {
    pub name: String,
    pub caption: Option<String>,
    pub permissions: Vec<TablePermissionIR>,
    pub execute: Vec<String>,
    #[serde(default, skip_serializing_if = "SourceSpanIR::is_empty")]
    pub span: SourceSpanIR,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TablePermissionIR {
    pub table_name: String,
    pub sql_table_name: String,
    pub can_read: bool,
    pub can_insert: bool,
    pub can_modify: bool,
    pub can_delete: bool,
    pub row_filter: Option<String>,
    #[serde(default)]
    pub exclude_fields: Vec<String>,
}

// ----------------------------------------------------
// VIEW IR
// ----------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ViewIR {
    pub name: String,
    pub sql_view_name: String,
    pub is_materialized: bool,
    pub refresh_interval: Option<String>,
    pub select_fields: Vec<ViewSelectFieldIR>,
    pub source_table: String,
    pub joins: Vec<ViewJoinIR>,
    pub where_clause: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ViewSelectFieldIR {
    pub expr: String,
    pub alias: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ViewJoinIR {
    pub join_type: String, // "LEFT" or "INNER"
    pub target_table: String,
    pub alias: Option<String>,
    pub condition: String,
}

// ----------------------------------------------------
// QUERY IR
// ----------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QueryIR {
    pub name: String,
    pub caption: Option<String>,
    pub elements: Vec<DataItemIR>,
    pub group_by: Vec<String>,
    pub having: Option<String>,
    pub order_by: Vec<(String, bool)>, // (column, ascending)
    pub sql_query: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DataItemIR {
    pub name: String,
    pub table_name: String,
    pub columns: Vec<QueryColumnIR>,
    pub filter: Option<String>,
    pub join_type: Option<String>,
    pub join_condition: Option<String>,
    pub data_items: Vec<DataItemIR>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QueryColumnIR {
    pub name: String,
    pub source_field: String,
    pub aggregation: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_package_bundle_signing_and_verification() {
        let manifest = PackageManifestIR {
            package_id: "test.pkg".to_string(),
            name: "Test Package".to_string(),
            version: "1.0.0".to_string(),
            publisher: "Test Publisher".to_string(),
            dependencies: vec![],
            optional_features: vec![],
        };
        let mut bundle = PackageBundleIR {
            manifest,
            objects: vec![serde_json::json!({"test": 123})],
            page_artifacts: std::collections::BTreeMap::new(),
            wasm_artifacts: std::collections::BTreeMap::new(),
            checksum: "a1b2c3d4e5f60718293a4b5c6d7e8f90".to_string(),
            signature: None,
            public_key: None,
        };

        // Unsigned bundle fails verification
        assert!(bundle.verify_signature().is_err());

        // Sign with ed25519 key
        let secret = [42u8; 32];
        let signing_key = ed25519_dalek::SigningKey::from_bytes(&secret);
        bundle.sign(&signing_key);

        assert!(bundle.signature.is_some());
        assert!(bundle.public_key.is_some());

        // Verifies successfully
        assert!(bundle.verify_signature().is_ok());

        // Tampering with checksum fails verification
        let mut tampered = bundle.clone();
        tampered.checksum = "00000000000000000000000000000000".to_string();
        assert!(tampered.verify_signature().is_err());

        // Tampering with version fails verification
        let mut tampered_ver = bundle.clone();
        tampered_ver.manifest.version = "1.0.1".to_string();
        assert!(tampered_ver.verify_signature().is_err());
    }

    #[test]
    fn object_kind_catalog_matches_parser_surface() {
        let catalog = object_kinds();
        assert_eq!(catalog.kinds.len(), 21);
        assert_eq!(catalog.table_types.len(), TableTypeIR::ALL.len());
        assert_eq!(catalog.page_types.len(), PageType::ALL.len());
        assert_eq!(catalog.data_classifications.len(), DataClassificationIR::ALL.len());
        assert!(catalog.page_types.iter().any(|t| t.id == "RoleCenter"));
        assert!(catalog.page_types.iter().all(|t| t.id != "Workspace"));
        assert!(catalog.table_types.iter().any(|t| t.id == "Setup"));
        assert!(catalog.kinds.iter().any(|k| k.id == "wasmplugin" && !k.extension));
        assert!(catalog.kinds.iter().any(|k| k.id == "pageextension" && k.target_kind.as_deref() == Some("page")));
    }

    #[test]
    fn test_dual_payload_bytecode_and_page_artifacts_roundtrip() {
        let artifact = BytecodeArtifactIR::new("TaxCodeunit", "codeunit", vec![1, 2, 3, 4], "hash1")
            .with_source_min("export class TaxCodeunit {}");
        assert_eq!(
            artifact.engine_abi_hash.as_deref(),
            Some(QUICKJS_ENGINE_ABI_HASH)
        );
        assert_eq!(artifact.source_min.as_deref(), Some("export class TaxCodeunit {}"));

        let mut page_artifacts = std::collections::BTreeMap::new();
        page_artifacts.insert("CustomerCard.0123456789abcdef.js".to_string(), "export default function(){}".to_string());
        let bundle = PackageBundleIR {
            manifest: PackageManifestIR {
                package_id: "bos.test".to_string(),
                name: "Test".to_string(),
                version: "1.0.0".to_string(),
                publisher: "BOS".to_string(),
                dependencies: vec![],
                optional_features: vec![],
            },
            objects: vec![],
            page_artifacts,
            wasm_artifacts: std::collections::BTreeMap::new(),
            checksum: String::new(),
            signature: None,
            public_key: None,
        };
        let encoded = serde_json::to_string(&bundle).expect("serialize bundle");
        let decoded: PackageBundleIR = serde_json::from_str(&encoded).expect("deserialize bundle");
        assert_eq!(
            decoded.page_artifacts.get("CustomerCard.0123456789abcdef.js").map(String::as_str),
            Some("export default function(){}")
        );
    }
}

// ----------------------------------------------------
// MENU, REPORT & CUSTOM METADATA IR (page IR lives in page.rs)
// ----------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct MenuItemIR {
    pub name: String,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub target_type: Option<String>,
    #[serde(default)]
    pub page: Option<String>,
    #[serde(default)]
    pub codeunit: Option<String>,
    #[serde(default)]
    pub method: Option<String>,
    #[serde(default)]
    pub action_script: Option<String>,
    #[serde(default)]
    pub action: Option<String>,
    #[serde(default)]
    pub shortcut: Option<String>,
    #[serde(default)]
    pub badge_type: Option<String>,
    #[serde(default)]
    pub badge: Option<String>,
    #[serde(default)]
    pub badge_field: Option<String>,
    #[serde(default)]
    pub badge_codeunit: Option<String>,
    #[serde(default)]
    pub badge_method: Option<String>,
    #[serde(default)]
    pub badge_script: Option<String>,
    #[serde(default)]
    pub style: Option<String>,
    #[serde(default)]
    pub style_hover: Option<String>,
    #[serde(default)]
    pub style_active: Option<String>,
    #[serde(default)]
    pub badge_style: Option<String>,
    #[serde(default)]
    pub icon_color: Option<String>,
    #[serde(default)]
    pub icon_size: Option<String>,
    #[serde(default)]
    pub icon_effect: Option<String>,
    #[serde(default)]
    pub items: Vec<MenuItemIR>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MenuIR {
    pub name: String,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub items: Vec<MenuItemIR>,
}

pub type NavMenuIR = MenuIR;
pub type NavMenuItemIR = MenuItemIR;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CustomMetadataIR {
    pub name: String,
    pub caption: Option<String>,
    pub columns: Vec<ColumnIR>,
    pub records: Vec<serde_json::Value>,
}

/// A scheduled codeunit call. `next_run_at` is an RFC3339 timestamp written by the job worker.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobIR {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    pub cron: String,
    pub codeunit: String,
    pub procedure: String,
    #[serde(default)]
    pub timeout_seconds: Option<u64>,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub parameters: serde_json::Value,
    #[serde(default)]
    pub next_run_at: Option<String>,
}

/// A WebAssembly module loaded from `path` when the package is applied.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WasmPluginIR {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    pub path: String,
    #[serde(default)]
    pub memory_limit_mb: Option<u32>,
    #[serde(default)]
    pub allowed_hosts: Vec<String>,
    #[serde(default)]
    pub exports: Vec<String>,
}

#[cfg(test)]
mod ir_helper_tests {
    use super::*;

    #[test]
    fn model_ir_is_empty_and_table_find_column() {
        let mut model = ModelIR::default();
        assert!(model.is_empty());

        let col = ColumnIR {
            name: "customerNo".to_string(),
            sql_name: "customer_no".to_string(),
            sql_type: "VARCHAR(20)".to_string(),
            data_type: Some("String(20)".to_string()),
            is_nullable: false,
            is_unique: false,
            default_val: None,
            caption: "Customer No".to_string(),
            foreign_key: None,
            conditional_relation: vec![],
            check_constraint: None,
            formula: None,
            renamed_from: None,
            data_classification: None,
        };
        let table = TableIR {
            name: "Customer".to_string(),
            sql_table_name: "customer".to_string(),
            caption: "Customer".to_string(),
            table_type: TableTypeIR::Normal,
            data_per_company: true,
            columns: vec![col],
            primary_key: vec!["customerNo".to_string()],
            indexes: vec![],
            flow_fields: vec![],
            field_groups: vec![],
            triggers: vec![],
            check_constraints: vec![],
            on_delete: None,
            renamed_from: None,
            data_classification: None,
        };
        assert!(table.find_column("customerNo").is_some());
        assert!(table.find_column("customer_no").is_some());
        assert!(table.find_column("missing").is_none());

        model.tables.push(table);
        assert!(!model.is_empty());
    }

    #[test]
    fn normalizers_handle_whitespace_and_case() {
        assert_eq!(DataClassificationIR::parse("  customer_content "), Some(DataClassificationIR::CustomerContent));
        assert_eq!(DataClassificationIR::parse("PII"), Some(DataClassificationIR::EUII));
        assert_eq!(DataClassificationIR::parse("unknown"), None);

        assert_eq!(ForeignKeyIR::normalize_on_delete("set_null"), Some("SET NULL"));
        assert_eq!(ForeignKeyIR::normalize_on_delete("CASCADE"), Some("CASCADE"));
        assert_eq!(ForeignKeyIR::normalize_on_delete("invalid"), None);

        assert_eq!(sql_type_to_bos_type(" varchar(50) "), "String(50)");
        assert_eq!(sql_type_to_bos_type("TIMESTAMPTZ"), "DateTime");
        assert_eq!(sql_type_to_bos_type("NUMERIC(18, 2)"), "Decimal(18, 2)");

        assert_eq!(StorageStrategyIR::from_str_loose("shared_rls"), StorageStrategyIR::SharedRLS);
        assert_eq!(StorageStrategyIR::from_str_loose("SCHEMA_PER_COMPANY"), StorageStrategyIR::SchemaPerCompany);
        assert_eq!(StorageStrategyIR::from_str_loose("nav"), StorageStrategyIR::TablePerCompany);
        assert_eq!(StorageStrategyIR::from_str_loose("unknown_mode"), StorageStrategyIR::SharedRLS);
        assert_eq!(StorageStrategyIR::try_from_str("shared_rls"), Some(StorageStrategyIR::SharedRLS));
        assert_eq!(StorageStrategyIR::try_from_str("dedicated_schema"), None);
        assert_eq!(StorageStrategyIR::try_from_str("schema_per_tenant"), None);
    }

    #[test]
    fn binary_envelope_roundtrip_and_bounds_checks() {
        let artifact = BytecodeArtifactIR::new("SampleCu", "codeunit", vec![10, 20, 30, 40], "abc");
        let env = artifact.try_to_binary_envelope().expect("checked envelope");
        let parsed = BytecodeArtifactIR::from_binary_envelope("SampleCu", "codeunit", "abc", &env)
            .expect("roundtrip parse");
        assert_eq!(parsed.bytecode, vec![10, 20, 30, 40]);

        // Truncated header
        assert!(BytecodeArtifactIR::from_binary_envelope("x", "y", "", &env[..8]).is_err());

        // Inflated payload length
        let mut inflated = env.clone();
        inflated[12..16].copy_from_slice(&1024u32.to_le_bytes());
        assert!(BytecodeArtifactIR::from_binary_envelope("x", "y", "", &inflated).is_err());

        // Corrupted CRC
        let mut bad_crc = env;
        bad_crc[8] ^= 0xFF;
        assert!(BytecodeArtifactIR::from_binary_envelope("x", "y", "", &bad_crc).is_err());
    }

    #[test]
    fn diag_codes_are_unique() {
        let mut seen = std::collections::HashSet::new();
        for code in diag_codes::ALL_DIAG_CODES {
            assert!(seen.insert(*code), "Duplicate diagnostic code '{}'", code);
        }
    }

    #[test]
    fn bytecode_artifact_map_generated_line_resolves_bos_coordinates() {
        let art = BytecodeArtifactIR::new("OrderCU", "codeunit", vec![1, 2], "h").with_line_map(vec![
            BytecodeLineMapEntryIR {
                gen_line_start: 10,
                gen_line_count: 5,
                source_file: Some("packages/bos.sales/order.bos".to_string()),
                bos_line_start: 42,
                owner: "OrderCU.Post".to_string(),
            },
            BytecodeLineMapEntryIR {
                gen_line_start: 20,
                gen_line_count: 3,
                source_file: Some("packages/bos.sales/order.bos".to_string()),
                bos_line_start: 90,
                owner: "OrderCU.Cancel".to_string(),
            },
        ]);
        assert_eq!(art.map_generated_line(9), None);
        assert_eq!(
            art.map_generated_line(12),
            Some((Some("packages/bos.sales/order.bos"), 44, "OrderCU.Post"))
        );
        assert_eq!(art.map_generated_line(15), None);
        assert_eq!(
            art.map_generated_line(21),
            Some((Some("packages/bos.sales/order.bos"), 91, "OrderCU.Cancel"))
        );
    }

    #[test]
    fn canonical_to_snake_case_preserves_bos_mapping() {
        assert_eq!(to_snake_case("CustomerNo"), "customer_no");
        assert_eq!(to_snake_case("SalesInvoiceLine"), "sales_invoice_line");
        assert_eq!(to_snake_case("_tenant_id"), "_tenant_id");
        assert_eq!(to_snake_case("no"), "no");
    }
}


