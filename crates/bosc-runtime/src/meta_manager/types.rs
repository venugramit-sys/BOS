use bosc_ir::{
    ColumnIR, ConditionalRelationBranchIR, DataClassificationIR, ForeignKeyIR, sql_type_to_bos_type,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use crate::RuntimeError;
use crate::schema_sync::SchemaSyncReport;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemProvisionStatus {
    pub is_provisioned: bool,
    pub kernel_version: Option<String>,
    pub schema_version: Option<String>,
    pub status: Option<String>,
    pub storage_strategy: Option<String>,
    pub provisioned_at: Option<chrono::DateTime<chrono::Utc>>,
    pub meta_objects_count: i64,
    pub tenants_count: i64,
    pub companies_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ColumnDefinition {
    pub name: String,
    pub sql_type: String,
    #[serde(default)]
    pub data_type: Option<String>,
    pub is_nullable: Option<bool>,
    pub is_unique: Option<bool>,
    pub default_val: Option<String>,
    pub caption: Option<String>,
    pub foreign_key_table: Option<String>,
    pub foreign_key_column: Option<String>,
    /// `restrict` (default), `cascade`, `setNull` or `noAction`.
    #[serde(default)]
    pub foreign_key_on_delete: Option<String>,
    #[serde(default)]
    pub conditional_relation: Vec<ConditionalRelationBranchIR>,
    pub check_constraint: Option<String>,
    pub formula: Option<String>,
    /// Previous name of this field; the column is renamed in place and keeps its data.
    #[serde(default)]
    pub renamed_from: Option<String>,
    #[serde(default)]
    pub data_classification: Option<String>,
}

impl ColumnDefinition {
    pub(super) fn to_column_ir(&self) -> Result<ColumnIR, RuntimeError> {
        let sql_name = crate::to_snake_case(&self.name);
        let is_nullable = self.is_nullable.unwrap_or(true);
        let foreign_key = match (&self.foreign_key_table, &self.foreign_key_column) {
            (Some(table), Some(column)) => {
                let raw = self.foreign_key_on_delete.as_deref().unwrap_or("restrict");
                let action = ForeignKeyIR::normalize_on_delete(raw).ok_or_else(|| {
                    RuntimeError::Internal(format!(
                        "Field '{}': onDelete '{raw}' is not one of restrict, cascade, setNull, noAction",
                        self.name
                    ))
                })?;
                if action == "SET NULL" && !is_nullable {
                    return Err(RuntimeError::Internal(format!(
                        "Field '{}': onDelete setNull needs a field that may be empty",
                        self.name
                    )));
                }
                Some(ForeignKeyIR {
                    target_table: crate::to_snake_case(table),
                    target_column: crate::to_snake_case(column),
                    on_delete: action.to_string(),
                })
            }
            (None, None) => None,
            _ => {
                return Err(RuntimeError::Internal(format!(
                    "Field '{}': a relation needs both foreign_key_table and foreign_key_column",
                    self.name
                )));
            }
        };
        let data_type = self
            .data_type
            .clone()
            .or_else(|| Some(sql_type_to_bos_type(&self.sql_type)));
        let data_classification = match &self.data_classification {
            Some(raw) if !raw.trim().is_empty() => Some(DataClassificationIR::parse(raw).ok_or_else(|| {
                RuntimeError::Internal(format!(
                    "Field '{}': dataClassification '{raw}' is not one of CustomerContent, EUII, EUPI, OII, AccountData, SystemMetadata, ToBeClassified",
                    self.name
                ))
            })?),
            _ => None,
        };
        Ok(ColumnIR {
            name: self.name.clone(),
            sql_name: sql_name.clone(),
            sql_type: self.sql_type.clone(),
            data_type,
            is_nullable,
            is_unique: self.is_unique.unwrap_or(false),
            default_val: self.default_val.clone(),
            caption: self.caption.clone().unwrap_or_else(|| self.name.clone()),
            foreign_key,
            conditional_relation: self.conditional_relation.clone(),
            check_constraint: self.check_constraint.clone(),
            formula: self.formula.clone(),
            renamed_from: self
                .renamed_from
                .as_deref()
                .map(crate::to_snake_case)
                .filter(|old| *old != sql_name),
            data_classification,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StateMachineDefinition {
    pub name: String,
    pub initial_state: String,
    pub transitions: Vec<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegisterMetaObjectRequest {
    pub object_type: String, // "table", "statemachine", "codeunit", "enum", "page", etc.
    pub name: String,
    pub package_name: Option<String>,
    pub version: Option<String>,
    pub caption: Option<String>,
    #[serde(alias = "table_type")]
    pub sub_type: Option<String>, // "Normal", "Document", "Ledger", "Card", "List", etc.
    pub data_per_company: Option<bool>,
    pub columns: Option<Vec<ColumnDefinition>>,
    pub primary_key: Option<Vec<String>>,
    pub check_constraints: Option<Vec<bosc_ir::CheckConstraintIR>>,
    pub state_machine: Option<StateMachineDefinition>,
    #[serde(alias = "definition_ir")]
    pub definition: Option<serde_json::Value>,
    /// Allow schema changes that delete or truncate data (dropping fields, narrowing types).
    #[serde(default)]
    pub allow_destructive: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegisterTableExtensionRequest {
    pub name: String,
    pub package_name: Option<String>,
    pub target_table: String,
    pub added_columns: Vec<ColumnDefinition>,
    pub added_indexes: Option<Vec<bosc_ir::IndexIR>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApplyTableScriptRequest {
    pub script: String,
    pub package_name: Option<String>,
    pub extension_name: Option<String>,
    #[serde(default)]
    pub dry_run: bool,
    #[serde(default)]
    pub allow_destructive: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApplyTableScriptResponse {
    pub success: bool,
    pub table_name: String,
    pub extension_name: String,
    pub compiled_ddl: String,
    pub compiled_ir: serde_json::Value,
    pub added_columns: Vec<String>,
    pub registered_codeunits: Vec<String>,
    pub applied: bool,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema_sync: Option<SchemaSyncReport>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompileScriptRequest {
    #[serde(default)]
    pub script: String,
    /// Optional multi-file sources (joined before compile). Studio Publish Package uses this.
    #[serde(default)]
    pub scripts: Vec<String>,
    #[serde(default)]
    pub package_name: Option<String>,
    #[serde(default)]
    pub apply: bool,
    #[serde(default)]
    pub allow_destructive: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompileScriptResponse {
    pub success: bool,
    pub compiled_ddl: String,
    pub compiled_ir: serde_json::Value,
    pub tables_extended: Vec<String>,
    pub tables_created: Vec<String>,
    pub codeunits_registered: Vec<String>,
    pub applied: bool,
    pub message: String,
    #[serde(default)]
    pub diagnostics: Vec<bosc_ir::CompilerDiagnosticIR>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema_sync: Option<SchemaSyncReport>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetaObjectSummary {
    pub object_id: Uuid,
    pub object_type: String,
    pub object_name: String,
    pub package_name: String,
    pub version: String,
    pub caption: Option<String>,
    #[serde(alias = "table_type")]
    pub sub_type: Option<String>,
    pub status: String,
    pub created_at: chrono::DateTime<chrono::Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feature: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub definition: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetaFieldInfo {
    pub field_id: Uuid,
    pub field_name: String,
    pub field_type: String,
    pub sql_type: String,
    pub is_primary_key: bool,
    pub is_nullable: bool,
    pub is_unique: bool,
    pub is_flowfield: bool,
    pub default_val: Option<String>,
    pub caption: Option<String>,
    pub ordinal_position: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetaRelationInfo {
    pub relation_id: Uuid,
    pub from_table: String,
    pub from_column: String,
    pub to_table: String,
    pub to_column: String,
    pub cardinality: String,
    pub on_delete: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MetaObjectDetails {
    pub summary: MetaObjectSummary,
    #[serde(default)]
    pub object_type: String,
    pub fields: Vec<MetaFieldInfo>,
    pub relations: Vec<MetaRelationInfo>,
    #[serde(alias = "definition_ir")]
    pub definition: serde_json::Value,
    #[serde(default)]
    pub source_script: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeleteObjectResponse {
    pub deleted: bool,
    pub dry_run: bool,
    pub object_name: String,
    pub object_type: String,
    pub package_name: String,
    pub dependents: Vec<String>,
    /// Set when the name exists in more than one package and the caller did not choose one.
    #[serde(default)]
    pub matches: Vec<String>,
    #[serde(default)]
    pub schema_sync: Option<SchemaSyncReport>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UninstallPackageResponse {
    pub deleted: bool,
    pub dry_run: bool,
    pub package_id: String,
    pub deleted_objects: Vec<String>,
    pub dependents: Vec<String>,
    #[serde(default)]
    pub schema_sync: Option<SchemaSyncReport>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PackageSummary {
    pub package_id: String,
    pub name: String,
    pub version: String,
    pub publisher: String,
    pub status: String,
    pub installed_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegisterPackageRequest {
    pub package_id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub publisher: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
}

/// Rewrite legacy FlowField filter DSL that used Assign (`=`) for equality.
/// The BOS-Script parser only accepts `==` (`TokenKind::Eq`) inside `where { … }`.
pub(super) fn normalize_flowfield_filter_dsl(filter: &str) -> String {
    let mut out = String::with_capacity(filter.len() + 8);
    let bytes = filter.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i] as char;
        if c == '=' {
            let prev = i.checked_sub(1).and_then(|p| bytes.get(p).copied()).unwrap_or(0) as char;
            let next = bytes.get(i + 1).copied().unwrap_or(0) as char;
            if prev != '=' && prev != '!' && prev != '<' && prev != '>' && next != '=' {
                out.push_str("==");
                i += 1;
                continue;
            }
        }
        out.push(c);
        i += 1;
    }
    out
}

