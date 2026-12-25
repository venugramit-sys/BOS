use crate::token::Span;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Program {
    pub items: Vec<Item>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Item {
    Table(TableDef),
    TableLogic(TableLogicDef),
    TableExtension(TableExtDef),
    TableLogicExtension(TableLogicExtDef),
    StateMachine(StateMachineDef),
    StateMachineExtension(StateMachineExtDef),
    Codeunit(CodeunitDef),
    Interface(InterfaceDef),
    Enum(EnumDef),
    EnumExtension(EnumExtDef),
    PermissionSet(PermissionSetDef),
    View(ViewDef),
    Query(QueryDef),
    Page(PageDef),
    PageExtension(PageExtDef),
    Menu(MenuDef),
    Report(ReportDef),
    ReportExtension(ReportExtDef),
    CustomMetadata(CustomMetadataDef),
    Job(JobDef),
    WasmPlugin(WasmPluginDef),
}

impl Item {
    /// Annotations attached at the top level (`@annotation ...`) before this declaration.
    pub fn annotations(&self) -> &[String] {
        match self {
            Item::Table(d) => &d.annotations,
            Item::TableLogic(d) => &d.annotations,
            Item::TableExtension(d) => &d.annotations,
            Item::TableLogicExtension(d) => &d.annotations,
            Item::StateMachine(d) => &d.annotations,
            Item::StateMachineExtension(d) => &d.annotations,
            Item::Codeunit(d) => &d.annotations,
            Item::Interface(d) => &d.annotations,
            Item::Enum(d) => &d.annotations,
            Item::EnumExtension(d) => &d.annotations,
            Item::PermissionSet(d) => &d.annotations,
            Item::View(d) => &d.annotations,
            Item::Query(d) => &d.annotations,
            Item::Page(d) => &d.annotations,
            Item::PageExtension(d) => &d.annotations,
            Item::Menu(d) => &d.annotations,
            Item::Report(d) => &d.annotations,
            Item::ReportExtension(d) => &d.annotations,
            Item::CustomMetadata(d) => &d.annotations,
            Item::Job(d) => &d.annotations,
            Item::WasmPlugin(d) => &d.annotations,
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Item::Table(d) => &d.name,
            Item::TableLogic(d) => &d.name,
            Item::TableExtension(d) => &d.name,
            Item::TableLogicExtension(d) => &d.name,
            Item::StateMachine(d) => &d.name,
            Item::StateMachineExtension(d) => &d.name,
            Item::Codeunit(d) => &d.name,
            Item::Interface(d) => &d.name,
            Item::Enum(d) => &d.name,
            Item::EnumExtension(d) => &d.name,
            Item::PermissionSet(d) => &d.name,
            Item::View(d) => &d.name,
            Item::Query(d) => &d.name,
            Item::Page(d) => &d.name,
            Item::PageExtension(d) => &d.name,
            Item::Menu(d) => &d.name,
            Item::Report(d) => &d.name,
            Item::ReportExtension(d) => &d.name,
            Item::CustomMetadata(d) => &d.name,
            Item::Job(d) => &d.name,
            Item::WasmPlugin(d) => &d.name,
        }
    }

    pub fn span(&self) -> Span {
        match self {
            Item::Table(d) => d.span,
            Item::TableLogic(d) => d.span,
            Item::TableExtension(d) => d.span,
            Item::TableLogicExtension(d) => d.span,
            Item::StateMachine(d) => d.span,
            Item::StateMachineExtension(d) => d.span,
            Item::Codeunit(d) => d.span,
            Item::Interface(d) => d.span,
            Item::Enum(d) => d.span,
            Item::EnumExtension(d) => d.span,
            Item::PermissionSet(d) => d.span,
            Item::View(d) => d.span,
            Item::Query(d) => d.span,
            Item::Page(d) => d.span,
            Item::PageExtension(d) => d.span,
            Item::Menu(d) => d.span,
            Item::Report(d) => d.span,
            Item::ReportExtension(d) => d.span,
            Item::CustomMetadata(d) => d.span,
            Item::Job(d) => d.span,
            Item::WasmPlugin(d) => d.span,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobDef {
    pub name: String,
    #[serde(default)]
    pub annotations: Vec<String>,
    pub description: Option<String>,
    pub cron: String,
    pub codeunit: String,
    pub procedure: String,
    pub timeout_seconds: Option<u64>,
    pub enabled: bool,
    pub parameters: Vec<Property>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WasmPluginDef {
    pub name: String,
    #[serde(default)]
    pub annotations: Vec<String>,
    pub description: Option<String>,
    pub path: String,
    pub memory_limit_mb: Option<u32>,
    pub allowed_hosts: Vec<String>,
    pub exports: Vec<String>,
    pub span: Span,
}


// ----------------------------------------------------
// TABLE AST
// ----------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FieldGroupDef {
    pub name: String,
    pub fields: Vec<String>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableDef {
    pub name: String,
    #[serde(default)]
    pub annotations: Vec<String>,
    pub properties: Vec<Property>,
    pub fields: Vec<FieldDef>,
    pub primary_key: Vec<String>,
    pub keys: Vec<KeyDef>,
    #[serde(default)]
    pub field_groups: Vec<FieldGroupDef>,
    pub triggers: Vec<TriggerDef>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableLogicDef {
    pub name: String,
    #[serde(default)]
    pub annotations: Vec<String>,
    pub target_table: String,
    pub field_validations: Vec<FieldValidationDef>,
    pub triggers: Vec<TriggerDef>,
    pub methods: Vec<MethodDef>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableLogicExtDef {
    pub name: String,
    #[serde(default)]
    pub annotations: Vec<String>,
    pub target_table: String,
    pub field_validations: Vec<FieldValidationDef>,
    pub triggers: Vec<TriggerDef>,
    pub methods: Vec<MethodDef>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FieldValidationDef {
    pub field_name: String,
    pub param_name: String,
    pub old_param_name: Option<String>,
    pub body: Block,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableExtDef {
    pub name: String,
    #[serde(default)]
    pub annotations: Vec<String>,
    pub target_table: String,
    pub fields: Vec<FieldDef>,
    pub keys: Vec<KeyDef>,
    pub triggers: Vec<TriggerDef>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Property {
    pub name: String,
    pub value: Expr,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FieldDef {
    pub name: String,
    pub field_type: FieldType,
    pub properties: Vec<Property>,
    pub computed: Option<ComputedFormula>,
    pub relation: Option<TableRelationAST>,
    pub validate_block: Option<Block>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum TableRelationAST {
    Simple {
        target_table: String,
        target_column: String,
    },
    Conditional(Vec<ConditionalRelationBranchAST>),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConditionalRelationBranchAST {
    pub condition: Option<String>,
    pub target_table: String,
    pub target_column: String,
    pub table_filter: Option<String>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum FieldType {
    UUID,
    String(Option<usize>),
    Integer,
    BigInt,
    Decimal(usize, usize),
    Boolean,
    Date,
    DateTime,
    Enum(String),
    Json,
    Blob,
    FlowFilter(String),
    // Enhanced Semantic Sub-Data Types
    Code(Option<usize>),
    Name(Option<usize>),
    Description(Option<usize>),
    Money(Option<String>),
    Amount(Option<String>),
    UnitPrice,
    Quantity(Option<String>),
    Percent,
    Email,
    Phone,
    Url,
    Secret,
    PasswordHash,
    IpAddress,
    Hash256,
    Id,
    PostingDate,
    CreatedAt,
    UpdatedAt,
    DurationMinutes,
    Rating(Option<i64>),
    IntegerRange(i64, i64),
    Custom(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KeyDef {
    #[serde(default)]
    pub name: Option<String>,
    pub fields: Vec<String>,
    pub unique: bool,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum AggregationFunc {
    Sum,
    Average,
    Count,
    Min,
    Max,
    Lookup,
    Exist,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ComputedFormula {
    pub func: AggregationFunc,
    pub target_table: String,
    pub target_field: Option<String>,
    pub filter: Expr,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TriggerDef {
    pub name: String,
    pub params: Vec<String>,
    pub body: Block,
    pub span: Span,
}

// ----------------------------------------------------
// STATE MACHINE AST
// ----------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StateMachineDef {
    pub name: String,
    #[serde(default)]
    pub annotations: Vec<String>,
    pub target_table: String,
    pub status_field: String,
    pub properties: Vec<Property>,
    pub states: Vec<StateDef>,
    pub transitions: Vec<TransitionDef>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StateMachineExtDef {
    pub name: String,
    #[serde(default)]
    pub annotations: Vec<String>,
    pub target_state_machine: String,
    pub states: Vec<StateDef>,
    pub transitions: Vec<TransitionDef>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StateDef {
    pub name: String,
    pub properties: Vec<Property>,
    pub timeout: Option<TimeoutDef>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TimeoutDef {
    pub duration_expr: Expr,
    pub escalate_to: Option<String>,
    pub action_name: Option<String>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TransitionDef {
    pub name: String,
    pub from_states: Vec<String>,
    pub to_state: String,
    pub properties: Vec<Property>,
    pub guard: Option<Block>,
    pub approval_matrix: Option<Vec<ApprovalTierDef>>,
    pub params: Vec<FieldDef>,
    pub on_transition: Option<Block>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ApprovalTierDef {
    pub name: String,
    pub condition: Expr,
    pub roles: Vec<String>,
    pub span: Span,
}

// ----------------------------------------------------
// CODEUNIT, INTERFACE, ENUM AST
// ----------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CodeunitDef {
    pub name: String,
    pub bound_table: Option<String>,
    pub annotations: Vec<String>,
    pub properties: Vec<Property>,
    pub methods: Vec<MethodDef>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MethodDef {
    pub name: String,
    pub is_public: bool,
    pub is_static: bool,
    pub annotations: Vec<String>,
    pub params: Vec<ParamDef>,
    pub return_type: Option<String>,
    pub body: Block,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParamDef {
    pub name: String,
    pub param_type: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InterfaceDef {
    pub name: String,
    #[serde(default)]
    pub annotations: Vec<String>,
    pub properties: Vec<Property>,
    pub methods: Vec<InterfaceMethodDef>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InterfaceMethodDef {
    pub name: String,
    pub params: Vec<ParamDef>,
    pub return_type: Option<String>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EnumDef {
    pub name: String,
    #[serde(default)]
    pub annotations: Vec<String>,
    pub implements_interface: Option<String>,
    pub extensible: bool,
    pub properties: Vec<Property>,
    pub members: Vec<EnumMemberDef>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EnumExtDef {
    pub name: String,
    #[serde(default)]
    pub annotations: Vec<String>,
    pub target_enum: String,
    pub members: Vec<EnumMemberDef>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EnumMemberDef {
    pub name: String,
    pub bound_codeunit: Option<String>,
    pub span: Span,
}

// ----------------------------------------------------
// PERMISSIONSET AST
// ----------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PermissionSetDef {
    pub name: String,
    #[serde(default)]
    pub annotations: Vec<String>,
    pub properties: Vec<Property>,
    pub permissions: Vec<TablePermissionDef>,
    pub execute: Vec<String>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TablePermissionDef {
    pub table_name: String,
    pub actions: Vec<PermissionAction>,
    pub row_filter: Option<Expr>,
    #[serde(default)]
    pub exclude_fields: Vec<String>,
    pub span: Span,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PermissionAction {
    Read,
    Insert,
    Modify,
    Delete,
}

// ----------------------------------------------------
// VIEW AST
// ----------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ViewDef {
    pub name: String,
    #[serde(default)]
    pub annotations: Vec<String>,
    pub properties: Vec<Property>,
    pub select_fields: Vec<ViewSelectField>,
    pub source_table: String,
    pub joins: Vec<ViewJoinDef>,
    pub where_filter: Option<Expr>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ViewSelectField {
    pub field_expr: Expr,
    pub alias: Option<String>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ViewJoinDef {
    pub join_type: JoinType,
    pub target_table: String,
    pub alias: Option<String>,
    pub condition: Expr,
    pub span: Span,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum JoinType {
    Inner,
    Left,
}

// ----------------------------------------------------
// QUERY AST
// ----------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QueryDef {
    pub name: String,
    #[serde(default)]
    pub annotations: Vec<String>,
    pub properties: Vec<Property>,
    pub elements: Vec<DataItemDef>,
    pub group_by: Vec<String>,
    pub having: Option<Expr>,
    pub order_by: Vec<QueryOrderByDef>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DataItemDef {
    pub name: String,
    pub table_name: String,
    pub columns: Vec<QueryColumnDef>,
    pub filter: Option<Expr>,
    pub join_type: Option<JoinType>,
    pub join_condition: Option<Expr>,
    pub data_items: Vec<DataItemDef>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QueryColumnDef {
    pub name: String,
    pub source_field: String,
    pub aggregation: Option<AggregationFunc>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QueryOrderByDef {
    pub column: String,
    pub ascending: bool,
    pub span: Span,
}

// ----------------------------------------------------
// PAGE, PAGE EXTENSION, REPORT & CUSTOM METADATA AST
// ----------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PageViewDef {
    pub name: String,
    pub properties: Vec<Property>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PageDef {
    pub name: String,
    #[serde(default)]
    pub annotations: Vec<String>,
    pub source_table: Option<String>,
    pub page_type: String,
    pub properties: Vec<Property>,
    #[serde(default)]
    pub views: Vec<PageViewDef>,
    pub controls: Vec<PageControlDef>,
    pub actions: Vec<PageActionDef>,
    pub triggers: Vec<TriggerDef>,
    /// `variables { name: Type; }`: page globals bound by `field(name)` when no column matches.
    #[serde(default)]
    pub variables: Vec<PageVariableDef>,
    /// Page-level `style { ... }` block.
    #[serde(default)]
    pub style: Vec<Property>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PageExtDef {
    pub name: String,
    #[serde(default)]
    pub annotations: Vec<String>,
    pub target_page: String,
    pub properties: Vec<Property>,
    pub controls: Vec<PageControlDef>,
    pub actions: Vec<PageActionDef>,
    pub triggers: Vec<TriggerDef>,
    #[serde(default)]
    pub variables: Vec<PageVariableDef>,
    #[serde(default)]
    pub style: Vec<Property>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PageVariableDef {
    pub name: String,
    pub field_type: FieldType,
    #[serde(default)]
    pub properties: Vec<Property>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PageControlDef {
    pub kind: String, // "area", "group", "repeater", "part", "field"
    pub name: String,
    pub source_expr: Option<String>,
    pub properties: Vec<Property>,
    pub children: Vec<PageControlDef>,
    pub triggers: Vec<TriggerDef>,
    /// `style { background = primary; radius = md; }` block.
    #[serde(default)]
    pub style: Vec<Property>,
    /// `responsive { md = 6; hideBelow = sm; }` block.
    #[serde(default)]
    pub responsive: Vec<Property>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PageActionDef {
    /// `action`, `area`, `group`, `actionref`, `separator`, or an extension directive
    /// (`addFirst`, `addLast`, `addBefore`, `addAfter`, `modify`, `hide`, `moveBefore`, `moveAfter`).
    #[serde(default = "default_action_kind")]
    pub kind: String,
    pub name: String,
    /// Second positional argument: the referenced action of an `actionref(Name; Target)`.
    #[serde(default)]
    pub target: Option<String>,
    pub properties: Vec<Property>,
    pub on_action: Option<Block>,
    #[serde(default)]
    pub children: Vec<PageActionDef>,
    #[serde(default)]
    pub style: Vec<Property>,
    pub span: Span,
}

fn default_action_kind() -> String {
    "action".to_string()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MenuItemDef {
    pub name: String,
    pub properties: Vec<Property>,
    pub items: Vec<MenuItemDef>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MenuDef {
    pub name: String,
    #[serde(default)]
    pub annotations: Vec<String>,
    pub properties: Vec<Property>,
    pub items: Vec<MenuItemDef>,
    pub span: Span,
}

pub type NavMenuDef = MenuDef;
pub type NavMenuItemDef = MenuItemDef;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReportParameterDef {
    pub name: String,
    pub data_type: String,
    pub properties: Vec<Property>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReportColumnDef {
    pub name: String,
    pub source_expr: String,
    pub properties: Vec<Property>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReportDataSourceDef {
    pub name: String,
    pub source_type: String,
    pub source_name: String,
    pub properties: Vec<Property>,
    pub columns: Vec<ReportColumnDef>,
    pub triggers: Vec<TriggerDef>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReportDataItemDef {
    pub name: String,
    pub source_type: String,
    pub source_name: String,
    pub properties: Vec<Property>,
    pub columns: Vec<ReportColumnDef>,
    pub data_items: Vec<ReportDataItemDef>,
    pub triggers: Vec<TriggerDef>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReportControlDef {
    pub name: String,
    pub kind: String,
    pub properties: Vec<Property>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReportBandDef {
    pub band_type: String,
    pub properties: Vec<Property>,
    pub controls: Vec<ReportControlDef>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReportLayoutDef {
    pub name: String,
    pub layout_type: String,
    pub properties: Vec<Property>,
    pub bands: Vec<ReportBandDef>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReportDef {
    pub name: String,
    #[serde(default)]
    pub annotations: Vec<String>,
    pub source_table: Option<String>,
    pub properties: Vec<Property>,
    #[serde(default)]
    pub parameters: Vec<ReportParameterDef>,
    #[serde(default)]
    pub data_sources: Vec<ReportDataSourceDef>,
    #[serde(default)]
    pub data_items: Vec<ReportDataItemDef>,
    /// Columns written beside `dataset: Table`, kept until the analyzer builds the data item.
    #[serde(default)]
    pub columns: Vec<ReportColumnDef>,
    #[serde(default)]
    pub request_page: Option<PageDef>,
    #[serde(default)]
    pub layouts: Vec<ReportLayoutDef>,
    pub elements: Vec<DataItemDef>,
    pub triggers: Vec<TriggerDef>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReportExtDef {
    pub name: String,
    #[serde(default)]
    pub annotations: Vec<String>,
    pub target_report: String,
    pub properties: Vec<Property>,
    #[serde(default)]
    pub parameters: Vec<ReportParameterDef>,
    #[serde(default)]
    pub data_sources: Vec<ReportDataSourceDef>,
    #[serde(default)]
    pub data_items: Vec<ReportDataItemDef>,
    #[serde(default)]
    pub request_page: Option<PageDef>,
    #[serde(default)]
    pub layouts: Vec<ReportLayoutDef>,
    #[serde(default)]
    pub triggers: Vec<TriggerDef>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CustomMetadataDef {
    pub name: String,
    #[serde(default)]
    pub annotations: Vec<String>,
    pub properties: Vec<Property>,
    pub fields: Vec<FieldDef>,
    pub records: Vec<Vec<Property>>,
    pub span: Span,
}


// ----------------------------------------------------
// BLOCKS & EXPRESSIONS AST
// ----------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Block {
    #[serde(default)]
    pub raw_source: Option<String>,
    #[serde(default)]
    pub body_line: u32,
    #[serde(default)]
    pub body_column: u32,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Expr {
    Ident(String),
    StringLit(String),
    IntLit(i64),
    DecimalLit(String),
    BoolLit(bool),
    NullLit,
    ArrayLit(Vec<Expr>),
    MemberAccess {
        object: Box<Expr>,
        member: String,
    },
    Call {
        callee: Box<Expr>,
        args: Vec<Expr>,
    },
    Binary {
        left: Box<Expr>,
        op: BinaryOp,
        right: Box<Expr>,
    },
    Unary {
        op: UnaryOp,
        operand: Box<Expr>,
    },
    Range {
        start: Box<Expr>,
        end: Box<Expr>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum BinaryOp {
    Eq,
    NotEq,
    Lt,
    Lte,
    Gt,
    Gte,
    And,
    Or,
    In,
    Add,
    Sub,
    Mul,
    Div,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum UnaryOp {
    Not,
    Neg,
}

impl std::fmt::Display for FieldType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FieldType::UUID => write!(f, "UUID"),
            FieldType::String(Some(len)) => write!(f, "String({})", len),
            FieldType::String(None) => write!(f, "String"),
            FieldType::Integer => write!(f, "Integer"),
            FieldType::BigInt => write!(f, "BigInt"),
            FieldType::Decimal(p, s) => write!(f, "Decimal({}, {})", p, s),
            FieldType::Boolean => write!(f, "Boolean"),
            FieldType::Date => write!(f, "Date"),
            FieldType::DateTime => write!(f, "DateTime"),
            FieldType::Enum(name) => write!(f, "Enum({})", name),
            FieldType::Json => write!(f, "Json"),
            FieldType::Blob => write!(f, "Blob"),
            FieldType::FlowFilter(t) => write!(f, "FlowFilter({})", t),
            FieldType::Code(Some(len)) => write!(f, "Code({})", len),
            FieldType::Code(None) => write!(f, "Code"),
            FieldType::Name(Some(len)) => write!(f, "Name({})", len),
            FieldType::Name(None) => write!(f, "Name"),
            FieldType::Description(Some(len)) => write!(f, "Description({})", len),
            FieldType::Description(None) => write!(f, "Description"),
            FieldType::Money(Some(ccy)) => write!(f, "Money({})", ccy),
            FieldType::Money(None) => write!(f, "Money"),
            FieldType::Amount(Some(ccy_field)) => write!(f, "Amount({})", ccy_field),
            FieldType::Amount(None) => write!(f, "Amount"),
            FieldType::UnitPrice => write!(f, "UnitPrice"),
            FieldType::Quantity(Some(uom)) => write!(f, "Quantity({})", uom),
            FieldType::Quantity(None) => write!(f, "Quantity"),
            FieldType::Percent => write!(f, "Percent"),
            FieldType::Email => write!(f, "Email"),
            FieldType::Phone => write!(f, "Phone"),
            FieldType::Url => write!(f, "Url"),
            FieldType::Secret => write!(f, "Secret"),
            FieldType::PasswordHash => write!(f, "PasswordHash"),
            FieldType::IpAddress => write!(f, "IpAddress"),
            FieldType::Hash256 => write!(f, "Hash256"),
            FieldType::Id => write!(f, "Id"),
            FieldType::PostingDate => write!(f, "PostingDate"),
            FieldType::CreatedAt => write!(f, "CreatedAt"),
            FieldType::UpdatedAt => write!(f, "UpdatedAt"),
            FieldType::DurationMinutes => write!(f, "DurationMinutes"),
            FieldType::Rating(Some(max)) => write!(f, "Rating({})", max),
            FieldType::Rating(None) => write!(f, "Rating"),
            FieldType::IntegerRange(min, max) => write!(f, "Integer({}..{})", min, max),
            FieldType::Custom(c) => write!(f, "{}", c),
        }
    }
}
