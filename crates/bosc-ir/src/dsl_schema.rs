//! Canonical compiler-backed DSL schema for all 21 BOS meta-objects.
//!
//! Exposed to Studio (`GET /api/meta/dsl-schema`), CLI LSP (`bosc lsp`), and
//! parity-tested in `bosc-analyzer` so IDE autocomplete, hover, and validation
//! never drift from the parser and semantic analyzer.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::{
    ActionArea, ActionSelection, Breakpoint, ColorToken, DataClassificationIR, Density, Emphasis,
    ExtendedDatatype, Importance, PageControlKind, PageOpenMode, PageType, Radius,
    ReportAggregateFunc, ReportBandType, ReportControlKind, ReportDataSourceType, ReportLayoutType,
    Shadow, TableTypeIR,
    page::FieldControl,
};

pub const DSL_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SchemaOption {
    pub value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeaderClauseSchema {
    pub keyword: String,
    pub target_kind: String,
    #[serde(default)]
    pub allow_member_dot: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArgSpecSchema {
    pub name: String,
    pub value_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enum_ref: Option<String>,
    #[serde(default)]
    pub required: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PropertySchema {
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    pub value_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enum_ref: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    pub description: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub applies_to_kinds: Vec<String>,
    #[serde(default)]
    pub quoted: bool,
    #[serde(default)]
    pub customize: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TriggerSchema {
    pub name: String,
    pub signature: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockSchema {
    pub kind: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    pub description: String,
    pub syntax: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub arg_specs: Vec<ArgSpecSchema>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub properties: Vec<PropertySchema>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub child_blocks: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub triggers: Vec<TriggerSchema>,
    #[serde(default)]
    pub is_procedural: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MetaObjectSchema {
    pub kind: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aliases: Vec<String>,
    pub label: String,
    pub description: String,
    #[serde(default)]
    pub extension: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub header_clauses: Vec<HeaderClauseSchema>,
    pub canonical_assign: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub properties: Vec<PropertySchema>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocks: Vec<BlockSchema>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub triggers: Vec<TriggerSchema>,
    #[serde(default)]
    pub is_procedural_body: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FieldTypeSchema {
    pub name: String,
    pub snippet: String,
    pub description: String,
    pub sql_type: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DecoratorSchema {
    pub name: String,
    pub snippet: String,
    pub description: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub targets: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExprFunctionSchema {
    pub name: String,
    pub min_args: usize,
    pub max_args: usize,
    pub signature: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DslSchemaSpec {
    pub schema_version: u32,
    pub enums: BTreeMap<String, Vec<SchemaOption>>,
    pub page_type_allowed_controls: BTreeMap<String, Vec<String>>,
    pub meta_objects: Vec<MetaObjectSchema>,
    pub field_types: Vec<FieldTypeSchema>,
    pub field_modifiers: Vec<PropertySchema>,
    pub decorators: Vec<DecoratorSchema>,
    pub client_expr_functions: Vec<ExprFunctionSchema>,
}

fn opt(value: &str, label: Option<&str>, description: Option<&str>) -> SchemaOption {
    SchemaOption {
        value: value.to_string(),
        label: label.map(str::to_string),
        description: description.map(str::to_string),
    }
}

fn opts(values: &[&str]) -> Vec<SchemaOption> {
    values.iter().map(|v| opt(v, None, None)).collect()
}

fn prop(name: &str, value_type: &str, description: &str) -> PropertySchema {
    PropertySchema {
        name: name.to_string(),
        aliases: Vec::new(),
        value_type: value_type.to_string(),
        enum_ref: None,
        options: Vec::new(),
        description: description.to_string(),
        applies_to_kinds: Vec::new(),
        quoted: matches!(value_type, "string" | "icon" | "dimension" | "spacing"),
        customize: false,
    }
}

fn enum_prop(name: &str, enum_ref: &str, description: &str, quoted: bool) -> PropertySchema {
    PropertySchema {
        name: name.to_string(),
        aliases: Vec::new(),
        value_type: "enum".to_string(),
        enum_ref: Some(enum_ref.to_string()),
        options: Vec::new(),
        description: description.to_string(),
        applies_to_kinds: Vec::new(),
        quoted,
        customize: false,
    }
}

impl PropertySchema {
    fn aliases(mut self, list: &[&str]) -> Self {
        self.aliases = list.iter().map(|s| (*s).to_string()).collect();
        self
    }

    fn kinds(mut self, list: &[&str]) -> Self {
        self.applies_to_kinds = list.iter().map(|s| (*s).to_string()).collect();
        self
    }

    fn quoted(mut self, q: bool) -> Self {
        self.quoted = q;
        self
    }

    fn customizable(mut self) -> Self {
        self.customize = true;
        self
    }

    fn inline_opts(mut self, list: &[&str]) -> Self {
        self.options = list.iter().map(|s| (*s).to_string()).collect();
        self
    }
}

fn arg(name: &str, value_type: &str, enum_ref: Option<&str>, required: bool) -> ArgSpecSchema {
    ArgSpecSchema {
        name: name.to_string(),
        value_type: value_type.to_string(),
        enum_ref: enum_ref.map(str::to_string),
        required,
    }
}

fn trig(name: &str, signature: &str, description: &str) -> TriggerSchema {
    TriggerSchema {
        name: name.to_string(),
        signature: signature.to_string(),
        description: description.to_string(),
    }
}

fn clause(keyword: &str, target_kind: &str, allow_member_dot: bool) -> HeaderClauseSchema {
    HeaderClauseSchema {
        keyword: keyword.to_string(),
        target_kind: target_kind.to_string(),
        allow_member_dot,
    }
}

fn build_enums() -> BTreeMap<String, Vec<SchemaOption>> {
    let mut enums = BTreeMap::new();

    enums.insert(
        "pageTypes".to_string(),
        PageType::ALL
            .iter()
            .map(|t| opt(t.as_str(), None, None))
            .collect(),
    );
    enums.insert(
        "tableTypes".to_string(),
        TableTypeIR::ALL
            .iter()
            .map(|t| opt(t.as_str(), Some(t.label()), None))
            .collect(),
    );
    enums.insert(
        "dataClassifications".to_string(),
        DataClassificationIR::ALL
            .iter()
            .map(|c| opt(c.as_str(), Some(c.label()), None))
            .collect(),
    );
    enums.insert(
        "onDeleteActions".to_string(),
        vec![
            opt("restrict", None, Some("Prevent delete when child references exist (RESTRICT)")),
            opt("cascade", None, Some("Cascade delete to child rows (CASCADE)")),
            opt("setNull", None, Some("Set nullable FK column to NULL on parent delete (SET NULL)")),
            opt("noAction", None, Some("Defer referential check until end of statement (NO ACTION)")),
        ],
    );
    enums.insert(
        "fieldControls".to_string(),
        FieldControl::ALL
            .iter()
            .map(|c| opt(c.as_str(), None, None))
            .collect(),
    );
    enums.insert(
        "colorTokens".to_string(),
        ColorToken::ALL
            .iter()
            .map(|c| opt(c.as_str(), None, None))
            .collect(),
    );
    enums.insert("radius".to_string(), opts(&Radius::names()));
    enums.insert("shadow".to_string(), opts(&Shadow::names()));
    enums.insert("density".to_string(), opts(&Density::names()));
    enums.insert("emphasis".to_string(), opts(&Emphasis::names()));
    enums.insert("breakpoints".to_string(), opts(&Breakpoint::names()));
    enums.insert("importance".to_string(), opts(&Importance::names()));
    enums.insert("actionAreas".to_string(), opts(&ActionArea::names()));
    enums.insert("extendedDatatypes".to_string(), opts(&ExtendedDatatype::names()));
    enums.insert("openModes".to_string(), opts(&PageOpenMode::names()));
    enums.insert("actionSelections".to_string(), opts(&ActionSelection::names()));
    enums.insert(
        "layoutAreas".to_string(),
        vec![
            opt("Content", None, Some("Primary page body region")),
            opt("FactBoxes", None, Some("Right sidebar contextual insights / FactBoxes")),
            opt("RoleCenter", None, Some("Workspace / dashboard area")),
        ],
    );
    enums.insert(
        "usageCategories".to_string(),
        opts(&[
            "Lists",
            "Tasks",
            "Documents",
            "ReportsAndAnalysis",
            "Administration",
            "History",
            "None",
        ]),
    );
    enums.insert(
        "sourceKinds".to_string(),
        opts(&["table", "view", "query"]),
    );
    enums.insert("labelPositions".to_string(), opts(&["top", "left", "right", "none"]));
    enums.insert("flexGaps".to_string(), opts(&["sm", "md", "lg", "none"]));
    enums.insert("sizes".to_string(), opts(&["sm", "md", "lg", "xl"]));
    enums.insert("iconSizes".to_string(), opts(&["xs", "sm", "md", "lg", "xl", "2xl"]));
    enums.insert("fontSizes".to_string(), opts(&["xs", "sm", "base", "md", "lg", "xl", "2xl", "3xl"]));
    enums.insert(
        "fontWeights".to_string(),
        opts(&["normal", "medium", "semibold", "bold", "100", "200", "300", "400", "500", "600", "700", "800", "900"]),
    );
    enums.insert("textAligns".to_string(), opts(&["left", "center", "right", "justify"]));
    enums.insert("textTransforms".to_string(), opts(&["none", "uppercase", "lowercase", "capitalize"]));
    enums.insert("textDecorations".to_string(), opts(&["none", "underline", "line-through"]));
    enums.insert("borderStyles".to_string(), opts(&["solid", "dashed", "dotted", "double", "none", "hidden"]));
    enums.insert("overflows".to_string(), opts(&["visible", "hidden", "auto", "scroll", "clip"]));
    enums.insert("displays".to_string(), opts(&["block", "flex", "grid", "inline", "inline-block", "inline-flex", "none"]));
    enums.insert("justifyContents".to_string(), opts(&["start", "center", "end", "between", "around", "evenly"]));
    enums.insert("alignItems".to_string(), opts(&["start", "center", "end", "stretch", "baseline"]));
    enums.insert("flexDirections".to_string(), opts(&["row", "column", "row-reverse", "column-reverse"]));
    enums.insert("flexWraps".to_string(), opts(&["wrap", "nowrap"]));
    enums.insert("stateBadges".to_string(), opts(&["neutral", "info", "success", "warning", "danger"]));
    enums.insert("permissionFlags".to_string(), opts(&["R", "RI", "RIM", "RIMD", "RM", "RD", "I", "M", "D"]));
    enums.insert("aggregations".to_string(), opts(&["sum", "average", "count", "min", "max", "lookup", "exist"]));
    enums.insert("sortDirections".to_string(), opts(&["asc", "desc"]));
    enums.insert("booleans".to_string(), opts(&["true", "false"]));

    // Report IR enums
    enums.insert(
        "reportDataSourceTypes".to_string(),
        ReportDataSourceType::ALL.iter().map(|t| opt(t.as_str(), None, None)).collect(),
    );
    enums.insert(
        "reportLayoutTypes".to_string(),
        ReportLayoutType::ALL.iter().map(|t| opt(t.as_str(), None, None)).collect(),
    );
    enums.insert(
        "reportBandTypes".to_string(),
        ReportBandType::ALL.iter().map(|t| opt(t.as_str(), None, None)).collect(),
    );
    enums.insert(
        "reportControlKinds".to_string(),
        ReportControlKind::ALL.iter().map(|t| opt(t.as_str(), None, None)).collect(),
    );
    enums.insert(
        "reportAggregates".to_string(),
        ReportAggregateFunc::ALL.iter().map(|t| opt(t.as_str(), None, None)).collect(),
    );
    enums.insert("reportPreviewModes".to_string(), opts(&["Normal", "PrintLayout"]));
    enums.insert(
        "reportUsageCategories".to_string(),
        opts(&["ReportsAndAnalysis", "Documents", "Administration", "Tasks", "None"]),
    );
    enums.insert("navTargetTypes".to_string(), opts(&["page", "codeunit", "script", "action"]));
    enums.insert("navBadgeTypes".to_string(), opts(&["static", "field", "codeunit", "script"]));

    enums
}

fn build_page_type_allowed_controls() -> BTreeMap<String, Vec<String>> {
    use PageControlKind as K;
    let kinds = [
        K::Area, K::Group, K::Grid, K::Fixed, K::Repeater, K::Part, K::SystemPart, K::Field,
        K::Label, K::Image, K::Spacer, K::Divider, K::CueGroup, K::Cue, K::Headline,
        K::UserControl, K::Tabs, K::Tab, K::Flex, K::Split, K::Card, K::WizardStep,
        K::Container, K::Section, K::Header, K::Footer, K::Nav, K::Aside, K::Article, K::Action,
    ];
    let mut map = BTreeMap::new();
    for pt in PageType::ALL {
        let allowed = kinds
            .iter()
            .filter(|k| pt.allows((*k).clone()))
            .map(|k| k.as_str().to_string())
            .collect();
        map.insert(pt.as_str().to_string(), allowed);
    }
    map
}

fn style_properties() -> Vec<PropertySchema> {
    vec![
        prop("theme", "string", "Named theme preset identifier (e.g. vibrant-gradient-hub)").customizable(),
        enum_prop("background", "colorTokens", "Background color token or #rrggbb hex", false).aliases(&["backgroundColor", "bg"]).customizable(),
        enum_prop("textColor", "colorTokens", "Foreground text color token or #rrggbb hex", false).aliases(&["color", "foreground"]).customizable(),
        enum_prop("borderColor", "colorTokens", "Border color token or #rrggbb hex", false).aliases(&["border"]).customizable(),
        prop("borderWidth", "int", "Border width in pixels (0..8)").inline_opts(&["0", "1", "2", "4"]).customizable(),
        enum_prop("borderStyle", "borderStyles", "CSS border line style", false).customizable(),
        enum_prop("radius", "radius", "Corner radius token", false).aliases(&["borderRadius", "rounded"]).customizable(),
        enum_prop("shadow", "shadow", "Elevation shadow token", false).aliases(&["elevation"]).customizable(),
        enum_prop("density", "density", "Internal spacing density token", false).customizable(),
        prop("padding", "spacing", "Padding spacing (density token or CSS spacing e.g. 12px 16px)").customizable(),
        prop("margin", "spacing", "Outer margin spacing (e.g. 0, 16px, 8px 16px)").customizable(),
        prop("gap", "dimension", "Flex or grid gap dimension (e.g. 8px, 1rem)").customizable(),
        enum_prop("emphasis", "emphasis", "NAV/BC emphasis style (color + weight)", false).aliases(&["style"]).customizable(),
        prop("icon", "icon", "Lucide icon name in kebab-case").aliases(&["image"]).customizable(),
        enum_prop("iconSize", "iconSizes", "Icon size token or dimension (e.g. sm, 16px)", false).customizable(),
        enum_prop("iconColor", "colorTokens", "Icon foreground color token or #rrggbb hex", false).customizable(),
        enum_prop("iconBackground", "colorTokens", "Icon badge background color token or #rrggbb hex", false).aliases(&["iconBg"]).customizable(),
        enum_prop("iconRadius", "radius", "Icon container corner radius", false).customizable(),
        enum_prop("fontSize", "fontSizes", "Typography size token or dimension", false).aliases(&["textSize", "size"]).customizable(),
        enum_prop("fontWeight", "fontWeights", "Typography font weight", false).aliases(&["weight"]).customizable(),
        enum_prop("textAlign", "textAligns", "Text alignment", false).aliases(&["align"]).customizable(),
        prop("letterSpacing", "dimension", "Letter spacing (e.g. -0.5px, 0px, normal)").aliases(&["charSpace"]).customizable(),
        prop("lineHeight", "dimension", "Line height (e.g. 1.2, 1.5, 24px, normal)").customizable(),
        enum_prop("textTransform", "textTransforms", "Text case transformation", false).aliases(&["transform"]).customizable(),
        enum_prop("textDecoration", "textDecorations", "Text decoration line", false).aliases(&["decoration"]).customizable(),
        prop("width", "dimension", "Explicit CSS width (e.g. 100%, 320px, auto)").aliases(&["w"]).customizable(),
        prop("maxWidth", "dimension", "Maximum width (e.g. 40rem, 640px, 100%)").aliases(&["maxW"]).customizable(),
        prop("minWidth", "dimension", "Minimum width (e.g. 0, 280px)").aliases(&["minW"]).customizable(),
        prop("height", "dimension", "Explicit CSS height (e.g. auto, 100%, 300px)").aliases(&["h"]).customizable(),
        prop("minHeight", "dimension", "Minimum height (e.g. 6rem, 200px)").aliases(&["minH"]).customizable(),
        prop("maxHeight", "dimension", "Maximum height (e.g. 500px, 80vh)").aliases(&["maxH"]).customizable(),
        prop("opacity", "string", "Opacity between 0.0 and 1.0").inline_opts(&["1", "0.9", "0.75", "0.5", "0"]).customizable(),
        enum_prop("overflow", "overflows", "CSS overflow behavior", false).customizable(),
        enum_prop("display", "displays", "CSS display layout mode", false).customizable(),
        enum_prop("justifyContent", "justifyContents", "Flex/grid main-axis justification", false).aliases(&["justify"]).customizable(),
        enum_prop("alignItems", "alignItems", "Flex/grid cross-axis alignment", false).customizable(),
        enum_prop("flexDirection", "flexDirections", "Flex container direction", false).aliases(&["direction"]).customizable(),
        enum_prop("flexWrap", "flexWraps", "Flex line wrapping", false).aliases(&["wrap"]).customizable(),
    ]
}

fn responsive_properties() -> Vec<PropertySchema> {
    vec![
        prop("xs", "span", "12-column span at extra-small viewport (1..12)").inline_opts(&["12", "6", "4", "3"]).customizable(),
        prop("sm", "span", "12-column span at small viewport (1..12)").inline_opts(&["12", "6", "4", "3"]).customizable(),
        prop("md", "span", "12-column span at medium viewport (1..12)").inline_opts(&["12", "6", "4", "3"]).customizable(),
        prop("lg", "span", "12-column span at large viewport (1..12)").inline_opts(&["12", "6", "4", "3"]).customizable(),
        prop("xl", "span", "12-column span at extra-large viewport (1..12)").inline_opts(&["12", "6", "4", "3"]).customizable(),
        enum_prop("hideBelow", "breakpoints", "Hide control below this breakpoint", false).customizable(),
        enum_prop("importance", "importance", "NAV field importance (Promoted/Standard/Additional)", false).customizable(),
        prop("colSpan", "span", "Default medium-breakpoint column span (1..12)").aliases(&["columnSpan", "span"]).inline_opts(&["12", "6", "4", "3"]).customizable(),
    ]
}

fn page_properties(is_ext: bool) -> Vec<PropertySchema> {
    let mut props = Vec::new();
    if !is_ext {
        props.extend([
            enum_prop("pageType", "pageTypes", "Page archetype (Card, List, Document, Worksheet, ...)", false).aliases(&["page_type", "layout"]),
            prop("sourceTable", "table", "Primary source table bound to this page").aliases(&["source_table", "source"]).quoted(false),
            enum_prop("sourceKind", "sourceKinds", "Backing source kind (table, view, query)", true),
            prop("aboutTitle", "string", "Teaching/callout title shown on the page header").customizable(),
            prop("cardPageId", "page", "Card page opened when activating a row on a Worksheet or List page").aliases(&["cardPage", "cardPageID"]).quoted(false),
            prop("dataCaptionFields", "table_field_list", "Comma-separated or array fields shown as the record title").quoted(false),
            prop("editable", "bool", "Whether fields on the page are editable by default"),
            prop("insertAllowed", "bool", "Allow creating new records from this page"),
            prop("modifyAllowed", "bool", "Allow modifying existing records from this page"),
            prop("deleteAllowed", "bool", "Allow deleting records from this page"),
            prop("showFilter", "bool", "Show the filter bar on list-like pages"),
            prop("delayedInsert", "bool", "Defer SQL insert until the user leaves the row"),
            prop("refreshOnActivate", "bool", "Re-fetch page data when focus returns to the tab"),
            prop("publicAccess", "bool", "Allow unauthenticated access to this page (e.g. login or portal pages)").aliases(&["public_access"]),
            prop("showHeader", "bool", "Show or hide the default page header").aliases(&["show_header"]),
            prop("multipleNewLines", "bool", "Allow inserting multiple blank rows in worksheet/subform grids"),
            prop("autoSplitKey", "bool", "Auto-increment line_no keys between existing rows"),
            prop("showFooter", "bool", "Show or hide default Cancel/OK footer buttons on dialog pages"),
            enum_prop("usageCategory", "usageCategories", "Navigation / search category for this page", true),
            prop("instructionalText", "string", "Helper instructions displayed to the user"),
        ]);
    } else {
        props.extend([
            prop("isCustomization", "bool", "Marks extension as a tenant customization layer").aliases(&["customization"]),
            prop("scope", "string", "Customization visibility scope"),
        ]);
    }
    props.push(prop("caption", "string", "Display title of the page").aliases(&["label"]).customizable());
    props.push(prop("icon", "icon", "Lucide icon displayed in navigation and page tabs").aliases(&["image"]).customizable());
    props
}

fn control_properties() -> Vec<PropertySchema> {
    vec![
        prop("caption", "string", "Display label for this control").aliases(&["label"]).customizable(),
        prop("icon", "icon", "Lucide icon for this field, group, part, cue, or action")
            .kinds(&["field", "group", "part", "action", "actionref", "cue"])
            .customizable(),
        prop("tooltip", "string", "Hover tooltip text").aliases(&["toolTip"]).customizable(),
        prop("visible", "bool", "Static boolean or dynamic expression controlling visibility").customizable(),
        enum_prop("importance", "importance", "NAV FastTab visibility priority", false)
            .kinds(&["field"])
            .customizable(),
        prop("editable", "bool", "Static boolean or expression controlling editability").kinds(&["field"]),
        prop("enabled", "bool", "Static boolean or expression enabling interaction"),
        prop("readonly", "bool", "Shorthand for editable = false").aliases(&["readOnly"]).kinds(&["field"]),
        prop("hidden", "bool", "Shorthand for visible = false"),
        prop("required", "bool", "Mark field input as mandatory").aliases(&["showMandatory", "notBlank"]).kinds(&["field"]),
        enum_prop("control", "fieldControls", "Explicit UI widget override for a field", false).kinds(&["field"]),
        enum_prop("extendedDatatype", "extendedDatatypes", "Semantic input formatting (Email, Phone, Url, Masked, ...)", false).kinds(&["field"]),
        prop("decimalPlaces", "string", "Decimal precision range e.g. \"2:5\"").kinds(&["field"]),
        prop("numberFormat", "string", "Custom number display format string").kinds(&["field"]),
        prop("blankZero", "bool", "Render zero numeric values as blank").kinds(&["field"]),
        prop("multiline", "bool", "Render text input as multi-line textarea").aliases(&["multiLine"]).kinds(&["field"]),
        prop("placeholder", "string", "Input placeholder hint").kinds(&["field"]),
        prop("lookup", "bool", "Enable/disable foreign-key lookup dropdown").kinds(&["field"]),
        prop("lookupPageId", "page", "Page opened for record lookup").aliases(&["lookupPage"]).kinds(&["field"]).quoted(false),
        prop("drillDown", "bool", "Enable/disable FlowField drill-down link").kinds(&["field"]),
        prop("drillDownPageId", "page", "Page opened on FlowField/Cue drill-down").aliases(&["drillDownPage"]).kinds(&["field", "cue"]).quoted(false),
        prop("assistEdit", "bool", "Show assist-edit trigger button on input").kinds(&["field"]),
        prop("quickEntry", "bool", "Include field in Enter-key quick-entry tab order").kinds(&["field"]),
        prop("instructionalText", "string", "Helper text displayed on empty containers or fields"),
        prop("showWhen", "expr", "Client visibility expression (e.g. rec.status == \"Open\")").aliases(&["visibleWhen"]).quoted(false),
        prop("enableWhen", "expr", "Client enabled expression").aliases(&["enabledWhen"]).quoted(false),
        prop("editableWhen", "expr", "Client editable expression").kinds(&["field"]).quoted(false),
        prop("styleExpr", "expr", "Runtime Emphasis expression (e.g. rec.amount > 0 ? \"Favorable\" : \"Unfavorable\")").aliases(&["styleWhen"]).quoted(false),
        prop("cols", "int", "Number of grid columns").kinds(&["grid", "fixed", "group"]).inline_opts(&["1", "2", "3", "4"]),
        prop("ratio", "string", "Split pane ratio e.g. \"1:2\" or \"30% 70%\"").kinds(&["split"]),
        enum_prop("gap", "flexGaps", "Flex spacing gap token", false).kinds(&["flex", "grid"]),
        prop("src", "string", "Image source URL or field binding").kinds(&["image"]),
        enum_prop("size", "sizes", "Image or spacer size token", false).kinds(&["image", "spacer"]),
        prop("updatePropagation", "bool", "Propagate part changes to refresh parent page").kinds(&["part"]),
        prop("subPage", "page", "Target sub-page or FactBox page name").aliases(&["pagePart", "page"]).kinds(&["part"]).quoted(false),
        prop("showCaption", "bool", "Display or hide group/field caption"),
        enum_prop("labelPosition", "labelPositions", "Field label placement", false)
            .kinds(&["field", "label"])
            .customizable(),
        enum_prop("hideBelow", "breakpoints", "Hide below responsive breakpoint", false).customizable(),
        prop("colSpan", "span", "Grid column span (1..12)").aliases(&["columnSpan", "span"]).inline_opts(&["12", "6", "4", "3"]).customizable(),
    ]
}

fn action_properties() -> Vec<PropertySchema> {
    vec![
        prop("caption", "string", "Button or menu item caption").aliases(&["label"]),
        prop("icon", "icon", "Lucide icon name").aliases(&["image"]),
        prop("tooltip", "string", "Action hover tooltip").aliases(&["toolTip"]),
        prop("primary", "bool", "Highlight as primary / QuickEntry default action").aliases(&["promoted", "promotedIsBig", "promotes"]),
        prop("promotedOnly", "bool", "Show only in the Promoted ribbon bar"),
        prop("promotedCategory", "string", "Promoted action group category"),
        prop("isDefault", "bool", "Default Enter-key dialog action"),
        prop("inFooterBar", "bool", "Place action in dialog footer bar (true/false)"),
        prop("ellipsis", "bool", "Append '...' to indicate modal/confirmation"),
        prop("shortcut", "string", "Keyboard shortcut e.g. \"Ctrl+Enter\"").aliases(&["shortcutKey"]),
        prop("confirm", "string", "Confirmation prompt shown before running action").aliases(&["confirmationMessage"]),
        prop("visible", "bool", "Static boolean or visibility expression"),
        prop("enabled", "bool", "Static boolean or enabled expression"),
        prop("showWhen", "expr", "Client visibility expression").aliases(&["visibleWhen"]).quoted(false),
        prop("enableWhen", "expr", "Client enabled expression").aliases(&["enabledWhen"]).quoted(false),
        enum_prop("selection", "actionSelections", "Required row selection cardinality (none, single, multiple)", false),
        enum_prop("area", "actionAreas", "Ribbon action area", false),
        prop("group", "string", "Action group name").quoted(false),
        prop("openPage", "page", "Page opened when this action is triggered").aliases(&["runPage", "runPageId"]).quoted(false),
        enum_prop("runPageMode", "openModes", "Mode used when opening target page (View, Edit, Create)", false).aliases(&["openMode"]),
        prop("runCodeunit", "codeunit", "Codeunit invoked by this action").aliases(&["run", "runObject"]).quoted(false),
    ]
}

fn page_blocks(is_ext: bool) -> Vec<BlockSchema> {
    let style_blk = BlockSchema {
        kind: "style".to_string(),
        aliases: Vec::new(),
        description: "Validated design-token style overrides".to_string(),
        syntax: "style {\n    $0\n}".to_string(),
        arg_specs: Vec::new(),
        properties: style_properties(),
        child_blocks: Vec::new(),
        triggers: Vec::new(),
        is_procedural: false,
    };
    let resp_blk = BlockSchema {
        kind: "responsive".to_string(),
        aliases: Vec::new(),
        description: "Responsive 12-column spans and breakpoint visibility".to_string(),
        syntax: "responsive {\n    $0\n}".to_string(),
        arg_specs: Vec::new(),
        properties: responsive_properties(),
        child_blocks: Vec::new(),
        triggers: Vec::new(),
        is_procedural: false,
    };
    let link_blk = BlockSchema {
        kind: "link".to_string(),
        aliases: vec!["subPageLink".to_string(), "runPageLink".to_string()],
        description: "Bind child page fields to parent record expressions".to_string(),
        syntax: "subPageLink {\n    ${1:parent_id} = rec.${2:id};\n}".to_string(),
        arg_specs: Vec::new(),
        properties: Vec::new(),
        child_blocks: Vec::new(),
        triggers: Vec::new(),
        is_procedural: false,
    };

    let ctrl_props = control_properties();
    let act_props = action_properties();

    let all_layout_children = vec![
        "area", "group", "grid", "fixed", "repeater", "part", "systempart", "field",
        "label", "image", "spacer", "divider", "cuegroup", "cue", "headline", "usercontrol",
        "tabs", "tab", "flex", "split", "card", "wizardstep", "container", "section",
        "header", "footer", "nav", "aside", "article", "action",
        "addFirst", "addLast", "addBefore", "addAfter", "modify", "moveFirst", "moveLast",
        "moveBefore", "moveAfter", "replace", "hide", "wrap",
    ]
    .into_iter()
    .map(str::to_string)
    .collect::<Vec<_>>();

    let mut blocks = vec![
        BlockSchema {
            kind: "layout".to_string(),
            aliases: Vec::new(),
            description: "Visual hierarchy of areas, groups, repeaters, parts, and fields".to_string(),
            syntax: "layout {\n    area(Content) {\n        $0\n    }\n}".to_string(),
            arg_specs: Vec::new(),
            properties: Vec::new(),
            child_blocks: all_layout_children.clone(),
            triggers: Vec::new(),
            is_procedural: false,
        },
        BlockSchema {
            kind: "area".to_string(),
            aliases: vec!["region".to_string(), "regions".to_string()],
            description: "Top-level layout or action bar area".to_string(),
            syntax: "area(${1|Content,FactBoxes,RoleCenter|}) {\n    $0\n}".to_string(),
            arg_specs: vec![arg("name", "enum", Some("layoutAreas"), true)],
            properties: Vec::new(),
            child_blocks: all_layout_children.clone(),
            triggers: Vec::new(),
            is_procedural: false,
        },
        BlockSchema {
            kind: "group".to_string(),
            aliases: vec!["fasttab".to_string(), "accordion".to_string(), "panel".to_string(), "section".to_string()],
            description: "Collapsible FastTab or grouped card section".to_string(),
            syntax: "group(${1:General}) {\n    caption = \"${2:General}\";\n    $0\n}".to_string(),
            arg_specs: vec![arg("name", "ident", None, true)],
            properties: ctrl_props.clone(),
            child_blocks: all_layout_children.clone(),
            triggers: Vec::new(),
            is_procedural: false,
        },
        BlockSchema {
            kind: "repeater".to_string(),
            aliases: vec!["lines".to_string(), "kanban".to_string()],
            description: "Multi-record data grid (List, Worksheet, ListPart, Document lines)".to_string(),
            syntax: "repeater(${1:Lines}) {\n    $0\n}".to_string(),
            arg_specs: vec![arg("name", "ident", None, true)],
            properties: ctrl_props.clone(),
            child_blocks: vec!["field".to_string(), "action".to_string(), "style".to_string(), "responsive".to_string()],
            triggers: Vec::new(),
            is_procedural: false,
        },
        BlockSchema {
            kind: "field".to_string(),
            aliases: Vec::new(),
            description: "Data-bound input or column referencing a sourceTable field or page variable".to_string(),
            syntax: "field(${1:fieldName}) {\n    caption = \"${2:Label}\";\n}".to_string(),
            arg_specs: vec![arg("source", "source_field", None, true)],
            properties: ctrl_props.clone(),
            child_blocks: vec!["style".to_string(), "responsive".to_string()],
            triggers: vec![
                trig("onValidate", "onValidate(rec, ctx) { ... }", "Server-side field validation trigger"),
                trig("onLookup", "onLookup(rec, ctx) { ... }", "Custom lookup handler"),
                trig("onDrillDown", "onDrillDown(rec, ctx) { ... }", "Custom drill-down handler"),
                trig("onAssistEdit", "onAssistEdit(rec, ctx) { ... }", "Assist-edit button trigger"),
            ],
            is_procedural: false,
        },
        BlockSchema {
            kind: "part".to_string(),
            aliases: vec!["factbox".to_string(), "subform".to_string()],
            description: "Embeds a ListPart or CardPart page with subPageLink filtering".to_string(),
            syntax: "part(${1:Lines}, ${2:TargetPart}) {\n    subPageLink {\n        ${3:parent_id} = rec.${4:id};\n    }\n}".to_string(),
            arg_specs: vec![
                arg("name", "ident", None, true),
                arg("targetPage", "page", None, true),
            ],
            properties: ctrl_props.clone(),
            child_blocks: vec!["link".to_string(), "subPageLink".to_string(), "style".to_string(), "responsive".to_string()],
            triggers: Vec::new(),
            is_procedural: false,
        },
        BlockSchema {
            kind: "actions".to_string(),
            aliases: vec!["commands".to_string()],
            description: "Page toolbar, promoted actions, and dialog footer commands".to_string(),
            syntax: "actions {\n    area(Processing) {\n        $0\n    }\n}".to_string(),
            arg_specs: Vec::new(),
            properties: Vec::new(),
            child_blocks: vec![
                "area", "group", "action", "actionref", "separator",
                "addFirst", "addLast", "addBefore", "addAfter", "modify", "hide", "moveBefore", "moveAfter",
            ]
            .into_iter()
            .map(str::to_string)
            .collect(),
            triggers: Vec::new(),
            is_procedural: false,
        },
        BlockSchema {
            kind: "action".to_string(),
            aliases: vec!["command".to_string()],
            description: "Executable toolbar or dialog button".to_string(),
            syntax: "action(${1:ActionName}) {\n    caption = \"${2:Run}\";\n    onAction(rec, ctx) {\n        $0\n    }\n}".to_string(),
            arg_specs: vec![arg("name", "ident", None, true)],
            properties: act_props.clone(),
            child_blocks: vec!["style".to_string(), "runPageLink".to_string(), "link".to_string()],
            triggers: vec![trig("onAction", "onAction(rec, ctx) { ... }", "Executed when the user invokes the action")],
            is_procedural: false,
        },
        BlockSchema {
            kind: "actionref".to_string(),
            aliases: Vec::new(),
            description: "Promoted reference pointing to an action declared in Processing/Navigation".to_string(),
            syntax: "actionref(${1:ActionName_Promoted}; ${2:ActionName}) {}".to_string(),
            arg_specs: vec![
                arg("name", "ident", None, true),
                arg("targetAction", "action_name", None, true),
            ],
            properties: act_props,
            child_blocks: vec!["style".to_string()],
            triggers: Vec::new(),
            is_procedural: false,
        },
        BlockSchema {
            kind: "views".to_string(),
            aliases: Vec::new(),
            description: "Saved filter and sort presets for list pages".to_string(),
            syntax: "views {\n    view(${1:Active}) {\n        caption = \"${2:Active}\";\n        where = status == \"Active\";\n    }\n}".to_string(),
            arg_specs: Vec::new(),
            properties: Vec::new(),
            child_blocks: vec!["view".to_string()],
            triggers: Vec::new(),
            is_procedural: false,
        },
        BlockSchema {
            kind: "view".to_string(),
            aliases: Vec::new(),
            description: "Named list view preset".to_string(),
            syntax: "view(${1:ViewName}) {\n    caption = \"${2:View}\";\n}".to_string(),
            arg_specs: vec![arg("name", "ident", None, true)],
            properties: vec![
                prop("caption", "string", "Tab label for this view").aliases(&["label"]),
                prop("where", "expr", "Filter expression for this view").aliases(&["filter"]).quoted(false),
                prop("sort", "string", "Sort order expression").aliases(&["orderBy"]),
                prop("default", "bool", "Set as initial active view"),
            ],
            child_blocks: Vec::new(),
            triggers: Vec::new(),
            is_procedural: false,
        },
        BlockSchema {
            kind: "variables".to_string(),
            aliases: vec!["vars".to_string(), "var".to_string()],
            description: "Page-level variables bindable via field(varName) and ctx.page.variables".to_string(),
            syntax: "variables {\n    ${1:filterCode}: String(50);\n}".to_string(),
            arg_specs: Vec::new(),
            properties: Vec::new(),
            child_blocks: Vec::new(),
            triggers: Vec::new(),
            is_procedural: false,
        },
        BlockSchema {
            kind: "triggers".to_string(),
            aliases: Vec::new(),
            description: "Container for page lifecycle triggers".to_string(),
            syntax: "triggers {\n    onOpenPage(ctx) {\n        $0\n    }\n}".to_string(),
            arg_specs: Vec::new(),
            properties: Vec::new(),
            child_blocks: Vec::new(),
            triggers: page_triggers(),
            is_procedural: false,
        },
        style_blk,
        resp_blk,
        link_blk,
    ];

    // Remaining layout container & leaf controls share control properties
    for kind in [
        "grid", "fixed", "flex", "split", "tabs", "tab", "card", "wizardstep", "container",
        "header", "footer", "nav", "aside", "article", "cuegroup", "cue", "headline",
        "usercontrol", "systempart", "label", "image", "spacer", "divider", "separator",
    ] {
        blocks.push(BlockSchema {
            kind: kind.to_string(),
            aliases: Vec::new(),
            description: format!("Page control block `{kind}`"),
            syntax: format!("{kind}(${{1:Name}}) {{\n    $0\n}}"),
            arg_specs: vec![arg("name", "ident", None, false)],
            properties: ctrl_props.clone(),
            child_blocks: all_layout_children.clone(),
            triggers: Vec::new(),
            is_procedural: false,
        });
    }

    // Extension placement/modification directives
    let ext_directives = if is_ext {
        vec![
            "addFirst", "addLast", "addBefore", "addAfter", "modify", "moveFirst", "moveLast",
            "moveBefore", "moveAfter", "replace", "hide", "wrap",
        ]
    } else {
        vec!["modify", "hide"]
    };
    for dir in ext_directives {
        blocks.push(BlockSchema {
            kind: dir.to_string(),
            aliases: Vec::new(),
            description: format!("Extension directive `{dir}(Target)`"),
            syntax: format!("{dir}(${{1:Target}}) {{\n    $0\n}}"),
            arg_specs: vec![arg("anchor", "page_anchor", None, true)],
            properties: ctrl_props.clone(),
            child_blocks: all_layout_children.clone(),
            triggers: Vec::new(),
            is_procedural: false,
        });
    }

    blocks
}

fn page_triggers() -> Vec<TriggerSchema> {
    vec![
        trig("onOpenPage", "onOpenPage(ctx) { ... }", "Runs when the page initializes"),
        trig("onAfterGetRecord", "onAfterGetRecord(rec, ctx) { ... }", "Runs after loading a record into the page"),
        trig("onNewRecord", "onNewRecord(rec, ctx) { ... }", "Runs when initializing a new blank record"),
        trig("onInsertRecord", "onInsertRecord(rec, ctx) { ... }", "Runs before saving a newly created record"),
        trig("onModifyRecord", "onModifyRecord(rec, xRec, ctx) { ... }", "Runs before saving edits from the page"),
        trig("onDeleteRecord", "onDeleteRecord(rec, ctx) { ... }", "Runs before deleting a record from the page"),
        trig("onClosePage", "onClosePage(ctx) { ... }", "Runs when closing the page"),
    ]
}

fn field_types() -> Vec<FieldTypeSchema> {
    let ft = |name: &str, snippet: &str, sql: &str, desc: &str| FieldTypeSchema {
        name: name.to_string(),
        snippet: snippet.to_string(),
        description: desc.to_string(),
        sql_type: sql.to_string(),
    };
    vec![
        ft("Id", "Id", "UUID", "Auto-generated UUIDv7 primary identifier"),
        ft("UUID", "UUID", "UUID", "128-bit universally unique identifier"),
        ft("String", "String(${1:100})", "VARCHAR(n) | TEXT", "Bounded UTF-8 string (or unbounded without length)"),
        ft("Code", "Code(${1:20})", "VARCHAR(n)", "Uppercase trimmed business code"),
        ft("Name", "Name(${1:100})", "VARCHAR(n)", "Trimmed human-readable entity name"),
        ft("Description", "Description(${1:250})", "VARCHAR(n)", "Descriptive text column"),
        ft("Text", "Text", "TEXT", "Unbounded UTF-8 text"),
        ft("Integer", "Integer", "INTEGER", "32-bit signed integer (supports Integer(min..max))"),
        ft("BigInt", "BigInt", "BIGINT", "64-bit signed integer (alias: BigInteger)"),
        ft("Decimal", "Decimal(${1:18}, ${2:2})", "NUMERIC(p, s)", "Exact fixed-point numeric column"),
        ft("Money", "Money", "NUMERIC(38, 2)", "Exact currency amount rounded to currency scale"),
        ft("Amount", "Amount", "NUMERIC(38, 4)", "Monetary amount linked to currency field"),
        ft("UnitPrice", "UnitPrice", "NUMERIC(38, 6)", "Unit price with 6 decimal scale and >= 0 guard"),
        ft("Quantity", "Quantity", "NUMERIC(38, 4)", "Non-negative inventory/line quantity"),
        ft("Percent", "Percent", "NUMERIC(7, 4)", "Percentage constrained to 0..100"),
        ft("Boolean", "Boolean", "BOOLEAN", "Boolean true/false flag"),
        ft("Date", "Date", "DATE", "Calendar date (YYYY-MM-DD)"),
        ft("DateTime", "DateTime", "TIMESTAMPTZ", "UTC timestamp with timezone"),
        ft("PostingDate", "PostingDate", "DATE", "Accounting date validated against open posting periods"),
        ft("CreatedAt", "CreatedAt", "TIMESTAMPTZ", "Auto-populated insert timestamp"),
        ft("UpdatedAt", "UpdatedAt", "TIMESTAMPTZ", "Auto-updated modification timestamp"),
        ft("DurationMinutes", "DurationMinutes", "INTEGER", "Non-negative duration in minutes"),
        ft("Rating", "Rating(${1:5})", "INTEGER", "Integer rating constrained to 0..max"),
        ft("Email", "Email", "VARCHAR(254)", "RFC-5322 validated lowercase email address"),
        ft("Phone", "Phone", "VARCHAR(30)", "E.164 normalized phone number"),
        ft("Url", "Url", "VARCHAR(500)", "Validated HTTP/HTTPS URL"),
        ft("Secret", "Secret", "VARCHAR(255)", "Masked sensitive secret (never returned unmasked)"),
        ft("PasswordHash", "PasswordHash", "VARCHAR(255)", "Salted password hash storage"),
        ft("IpAddress", "IpAddress", "VARCHAR(45)", "IPv4/IPv6 network address"),
        ft("Hash256", "Hash256", "VARCHAR(64)", "64-character SHA-256 hex digest"),
        ft("Enum", "Enum(${1:EnumName})", "VARCHAR(50)", "Reference to a BOS enum meta-object"),
        ft("Json", "Json", "JSONB", "Binary indexed JSON document"),
        ft("Blob", "Blob", "BYTEA", "Binary large object"),
        ft("FlowFilter", "FlowFilter<${1:Date}>", "VARCHAR(100)", "Virtual FlowField filter dimension"),
    ]
}

fn table_field_properties() -> Vec<PropertySchema> {
    vec![
        prop("notNull", "bool", "Disallow NULL values (! modifier)"),
        prop("unique", "bool", "Create UNIQUE constraint (* modifier)"),
        prop("default", "expr", "SQL default value expression").quoted(false),
        prop("caption", "string", "Human-readable column label"),
        prop("editable", "bool", "Default editability on generated UI pages"),
        prop("visible", "bool", "Default visibility on generated UI pages"),
        prop("check", "expr", "PostgreSQL CHECK constraint expression").aliases(&["validate"]).quoted(false),
        prop("formula", "expr", "Generated/computed SQL expression").quoted(false),
        prop("relation", "table_relation", "Foreign key reference Table.field or conditional [when (...) => Table.field]").quoted(false),
        enum_prop("onDelete", "onDeleteActions", "Foreign key ON DELETE referential action", false),
        enum_prop("dataClassification", "dataClassifications", "Privacy/GDPR/DPDP classification", false).aliases(&["data_classification"]),
        prop("series", "string", "Number series code auto-assigned on insert").aliases(&["numberSeries"]),
        prop("copyFrom", "expr", "Auto-copy fields from related parent record on validate").aliases(&["copy_from"]).quoted(false),
        prop("renamedFrom", "string", "Previous SQL column name for zero-loss schema migration"),
        prop("flowField", "flowfield_formula", "Declarative SIFT subquery (sum, average, count, min, max, lookup, exist)").aliases(&["computed", "flow_field"]).quoted(false),
    ]
}

fn build_meta_objects() -> Vec<MetaObjectSchema> {
    let table_props = vec![
        enum_prop("tableType", "tableTypes", "Physical table classification (Normal, Document, Ledger, Setup, ...)", false).aliases(&["table_type"]),
        prop("caption", "string", "Human-readable table title"),
        prop("extensible", "bool", "Allow tableextension objects from dependent packages"),
        prop("dataPerCompany", "bool", "Isolate rows per company_id (true) or share globally across tenant (false)").aliases(&["data_per_company"]),
        enum_prop("dataClassification", "dataClassifications", "Default privacy/GDPR/DPDP data classification", false).aliases(&["data_classification"]),
        prop("auditTrail", "bool", "Enable automatic immutable audit log tracking").aliases(&["audit_trail"]),
        prop("ledger", "bool", "Enforce append-only ledger protection"),
        prop("renamedFrom", "string", "Previous table name for non-destructive rename migration"),
        enum_prop("onDelete", "onDeleteActions", "Default referential delete behavior", false),
    ];

    let table_blocks = vec![
        BlockSchema {
            kind: "primaryKey".to_string(),
            aliases: Vec::new(),
            description: "Declares single or composite primary key columns".to_string(),
            syntax: "primaryKey(${1:id});".to_string(),
            arg_specs: vec![arg("columns", "table_field", None, true)],
            properties: Vec::new(),
            child_blocks: Vec::new(),
            triggers: Vec::new(),
            is_procedural: false,
        },
        BlockSchema {
            kind: "key".to_string(),
            aliases: Vec::new(),
            description: "Declares a secondary B-Tree index (`key(col1, col2);`, `key idx_name(col1);`, or `unique key(col1);`)".to_string(),
            syntax: "key(${1:col1});".to_string(),
            arg_specs: vec![
                arg("columns", "table_field", None, true),
            ],
            properties: Vec::new(),
            child_blocks: Vec::new(),
            triggers: Vec::new(),
            is_procedural: false,
        },
        BlockSchema {
            kind: "fieldgroup".to_string(),
            aliases: vec!["fieldgroups".to_string()],
            description: "Defines DropDown or Brick field subsets for lookups and cards".to_string(),
            syntax: "fieldgroup(${1|DropDown,Brick|}, ${2:code}, ${3:name});".to_string(),
            arg_specs: vec![
                arg("groupName", "ident", None, true),
                arg("columns", "table_field", None, true),
            ],
            properties: Vec::new(),
            child_blocks: Vec::new(),
            triggers: Vec::new(),
            is_procedural: false,
        },
    ];

    let table_triggers = vec![
        trig("onInsert", "onInsert(rec, ctx) { ... }", "Pre-insert lifecycle hook"),
        trig("onModify", "onModify(rec, xRec, ctx) { ... }", "Pre-update lifecycle hook"),
        trig("onDelete", "onDelete(rec, ctx) { ... }", "Pre-delete lifecycle hook"),
        trig("onRename", "onRename(rec, xRec, ctx) { ... }", "Pre-rename primary-key hook"),
        trig("beforeInsert", "beforeInsert(rec, ctx) { ... }", "Hook executed before insert"),
        trig("afterInsert", "afterInsert(rec, ctx) { ... }", "Hook executed after insert"),
        trig("beforeModify", "beforeModify(rec, xRec, ctx) { ... }", "Hook executed before modify"),
        trig("afterModify", "afterModify(rec, xRec, ctx) { ... }", "Hook executed after modify"),
        trig("beforeDelete", "beforeDelete(rec, ctx) { ... }", "Hook executed before delete"),
        trig("afterDelete", "afterDelete(rec, ctx) { ... }", "Hook executed after delete"),
    ];

    let sm_blocks = vec![
        BlockSchema {
            kind: "state".to_string(),
            aliases: vec!["initial state".to_string()],
            description: "Declares a workflow state and record edit/delete locks".to_string(),
            syntax: "state ${1:Released} {\n    caption = \"${2:Released}\";\n    allowModify = false;\n}".to_string(),
            arg_specs: vec![arg("name", "ident", None, true)],
            properties: vec![
                prop("caption", "string", "Display label for this state"),
                enum_prop("badge", "stateBadges", "Status badge color tone", true),
                prop("initial", "bool", "Mark this state as the initial workflow state"),
                prop("allowModify", "bool", "Allow record edits while in this state").aliases(&["allow_modify"]),
                prop("allowDelete", "bool", "Allow record deletion while in this state").aliases(&["allow_delete"]),
            ],
            child_blocks: vec!["timeout".to_string()],
            triggers: Vec::new(),
            is_procedural: false,
        },
        BlockSchema {
            kind: "timeout".to_string(),
            aliases: Vec::new(),
            description: "Escalation SLA timeout while a record remains in this state".to_string(),
            syntax: "timeout(\"${1:48h}\") {\n    escalateTo = \"${2:Escalated}\";\n}".to_string(),
            arg_specs: vec![arg("duration", "string", None, true)],
            properties: vec![
                prop("escalateTo", "state", "Target state when timeout elapses").quoted(true),
                prop("action", "ident", "Action executed on timeout").quoted(false),
            ],
            child_blocks: Vec::new(),
            triggers: Vec::new(),
            is_procedural: false,
        },
        BlockSchema {
            kind: "transition".to_string(),
            aliases: Vec::new(),
            description: "Declares a guarded transition between workflow states".to_string(),
            syntax: "transition ${1:release} from ${2:Draft} to ${3:Released} {\n    caption = \"${4:Release}\";\n}".to_string(),
            arg_specs: Vec::new(),
            properties: vec![
                prop("from", "state_list", "Source state or array of states [Draft, Open]").quoted(false),
                prop("to", "state", "Destination state").quoted(false),
                prop("caption", "string", "Action label for transition button"),
                prop("icon", "icon", "Lucide icon for transition button"),
                prop("roles", "string_list", "Allowed role codes e.g. [\"ADMIN\", \"MANAGER\"]").quoted(false),
            ],
            child_blocks: vec!["guard".to_string(), "onTransition".to_string(), "effect".to_string(), "params".to_string(), "approvalMatrix".to_string()],
            triggers: vec![
                trig("guard", "guard(rec) { return true; }", "Boolean predicate allowing or blocking transition"),
                trig("onTransition", "onTransition(rec, ctx) { ... }", "Side effect executed inside transition transaction"),
                trig("effect", "effect(rec, ctx) { ... }", "Alias for onTransition side effect"),
            ],
            is_procedural: false,
        },
        BlockSchema {
            kind: "guard".to_string(),
            aliases: Vec::new(),
            description: "Transition guard script".to_string(),
            syntax: "guard(rec) {\n    return $0;\n}".to_string(),
            arg_specs: Vec::new(),
            properties: Vec::new(),
            child_blocks: Vec::new(),
            triggers: Vec::new(),
            is_procedural: true,
        },
        BlockSchema {
            kind: "onTransition".to_string(),
            aliases: vec!["effect".to_string()],
            description: "Transition side-effect script".to_string(),
            syntax: "onTransition(rec, ctx) {\n    $0\n}".to_string(),
            arg_specs: Vec::new(),
            properties: Vec::new(),
            child_blocks: Vec::new(),
            triggers: Vec::new(),
            is_procedural: true,
        },
        BlockSchema {
            kind: "params".to_string(),
            aliases: Vec::new(),
            description: "Typed input parameters collected when running the transition".to_string(),
            syntax: "params {\n    ${1:reason}: String(200);\n}".to_string(),
            arg_specs: Vec::new(),
            properties: Vec::new(),
            child_blocks: Vec::new(),
            triggers: Vec::new(),
            is_procedural: false,
        },
        BlockSchema {
            kind: "approvalMatrix".to_string(),
            aliases: Vec::new(),
            description: "Tiered role-based approval routing".to_string(),
            syntax: "approvalMatrix {\n    tier ${1:Tier1} {\n        condition = rec.amount > 0;\n        roles = [\"${2:MANAGER}\"];\n    }\n}".to_string(),
            arg_specs: Vec::new(),
            properties: Vec::new(),
            child_blocks: vec!["tier".to_string()],
            triggers: Vec::new(),
            is_procedural: false,
        },
        BlockSchema {
            kind: "tier".to_string(),
            aliases: Vec::new(),
            description: "Single approval tier condition and required roles".to_string(),
            syntax: "tier ${1:Level1} {\n    condition = true;\n    roles = [\"${2:MANAGER}\"];\n}".to_string(),
            arg_specs: vec![arg("name", "ident", None, true)],
            properties: vec![
                prop("condition", "expr", "Condition activating this approval tier").quoted(false),
                prop("roles", "string_list", "Required approver role codes").quoted(false),
            ],
            child_blocks: Vec::new(),
            triggers: Vec::new(),
            is_procedural: false,
        },
    ];

    let report_band_props = vec![
        prop("name", "string", "Explicit band name"),
        prop("height", "dimension", "Band height in mm, cm, pt, or in"),
        prop("dataItem", "ident", "Bound DataItem name").aliases(&["data_item"]).quoted(false),
        prop("groupOn", "expr", "Grouping expression").aliases(&["group_on"]).quoted(false),
        prop("resetPageNumber", "bool", "Reset page counter at band boundary").aliases(&["reset_page_number"]),
        prop("printAtBottom", "bool", "Pin band to physical bottom of page").aliases(&["print_at_bottom"]),
        prop("keepTogether", "bool", "Prevent page breaks inside this band").aliases(&["keep_together"]),
        prop("repeatOnNewPage", "bool", "Repeat header band on continuation pages").aliases(&["repeat_on_new_page"]),
        prop("pageBreakBefore", "bool", "Insert page break before band").aliases(&["page_break_before"]),
        prop("pageBreakAfter", "bool", "Insert page break after band").aliases(&["page_break_after"]),
        prop("fillEmptySpaceWithLines", "bool", "Pad remaining space with blank grid lines").aliases(&["fill_empty_space_with_lines"]),
        prop("condition", "expr", "Conditional visibility expression").quoted(false),
    ];

    let report_ctrl_props = vec![
        prop("x", "dimension", "Horizontal position").aliases(&["left"]),
        prop("y", "dimension", "Vertical position").aliases(&["top"]),
        prop("width", "dimension", "Control width").aliases(&["w"]),
        prop("height", "dimension", "Control height").aliases(&["h"]),
        prop("sourceExpr", "expr", "Bound expression or field").aliases(&["source_expr"]).quoted(false),
        prop("formatString", "string", "Display format pattern").aliases(&["format_string", "format"]),
        prop("canGrow", "bool", "Expand height to fit wrapped text").aliases(&["can_grow"]),
        prop("canShrink", "bool", "Collapse height when content is empty").aliases(&["can_shrink"]),
        prop("hideDuplicates", "bool", "Suppress repeated consecutive values").aliases(&["hide_duplicates"]),
        prop("barcodeFormat", "string", "Barcode symbology (QR, Code128, EAN13, DataMatrix)").aliases(&["barcode_format"]),
        prop("fontSize", "dimension", "Font size"),
        enum_prop("fontWeight", "fontWeights", "Font weight", true),
        prop("fontStyle", "string", "Font style (normal, italic)"),
        prop("fontFamily", "string", "Font family name"),
        prop("color", "string", "Text color"),
        prop("backgroundColor", "string", "Background fill color"),
        prop("borderColor", "string", "Border color"),
        enum_prop("textAlign", "textAligns", "Horizontal text alignment", true).aliases(&["align"]),
    ];

    let report_blocks = vec![
        BlockSchema {
            kind: "parameters".to_string(),
            aliases: vec!["params".to_string()],
            description: "Report parameter declarations shown on the Request Page".to_string(),
            syntax: "parameters {\n    ${1:startDate}: Date { caption = \"Start Date\"; };\n}".to_string(),
            arg_specs: Vec::new(),
            properties: vec![
                prop("caption", "string", "Parameter prompt label"),
                prop("default", "expr", "Default parameter value").quoted(false),
                prop("required", "bool", "Require parameter before running report"),
                prop("lookup", "table", "Lookup table for parameter selection").aliases(&["lookupTable"]).quoted(false),
            ],
            child_blocks: Vec::new(),
            triggers: Vec::new(),
            is_procedural: false,
        },
        BlockSchema {
            kind: "dataset".to_string(),
            aliases: Vec::new(),
            description: "Hierarchical report dataitems and data sources".to_string(),
            syntax: "dataset {\n    dataitem(${1:Header}; ${2:Table}) {\n        $0\n    }\n}".to_string(),
            arg_specs: Vec::new(),
            properties: Vec::new(),
            child_blocks: vec!["dataitem".to_string(), "datasource".to_string()],
            triggers: Vec::new(),
            is_procedural: false,
        },
        BlockSchema {
            kind: "dataitem".to_string(),
            aliases: Vec::new(),
            description: "Table/query cursor iterating rows in the report dataset".to_string(),
            syntax: "dataitem(${1:Lines}; ${2:Table}) {\n    column(${3:id}; ${4:id});\n}".to_string(),
            arg_specs: vec![
                arg("name", "ident", None, true),
                arg("source", "table", None, true),
            ],
            properties: vec![
                prop("requestFilterFields", "table_field_list", "Fields exposed on the Request Page for user filtering").aliases(&["request_filter_fields"]).quoted(false),
                prop("link", "expr", "Link filter to parent DataItem").aliases(&["dataItemLink"]).quoted(false),
                prop("where", "expr", "Static filter expression").quoted(false),
                prop("dataItemTableView", "string", "Permanent sort order and filters"),
                prop("printOnlyIfDetail", "bool", "Omit parent record if child dataitem has no rows"),
                prop("maxIteration", "int", "Safety iteration cap"),
            ],
            child_blocks: vec!["column".to_string(), "dataitem".to_string()],
            triggers: vec![
                trig("onPreDataItem", "onPreDataItem(ctx) { ... }", "Runs before iterating the DataItem"),
                trig("onAfterGetRecord", "onAfterGetRecord(rec, ctx) { ... }", "Runs for each fetched DataItem row"),
                trig("onPostDataItem", "onPostDataItem(ctx) { ... }", "Runs after completing DataItem iteration"),
            ],
            is_procedural: false,
        },
        BlockSchema {
            kind: "datasource".to_string(),
            aliases: Vec::new(),
            description: "Named auxiliary data source (table, query, view, codeunit, virtual)".to_string(),
            syntax: "datasource ${1:CompanyInfo} from table ${2:CompanyInformation} {\n    column(name; name);\n}".to_string(),
            arg_specs: Vec::new(),
            properties: vec![
                prop("requestFilterFields", "table_field_list", "Filterable fields").aliases(&["request_filter_fields"]).quoted(false),
            ],
            child_blocks: vec!["column".to_string()],
            triggers: Vec::new(),
            is_procedural: false,
        },
        BlockSchema {
            kind: "column".to_string(),
            aliases: Vec::new(),
            description: "Projected report dataset column".to_string(),
            syntax: "column(${1:colName}; ${2:fieldName});".to_string(),
            arg_specs: vec![
                arg("name", "ident", None, true),
                arg("sourceField", "table_field", None, true),
            ],
            properties: vec![
                prop("caption", "string", "Column caption"),
                prop("includeCaption", "bool", "Emit column caption into dataset metadata"),
                enum_prop("aggregate", "reportAggregates", "Column aggregate function", false),
            ],
            child_blocks: Vec::new(),
            triggers: Vec::new(),
            is_procedural: false,
        },
        BlockSchema {
            kind: "columns".to_string(),
            aliases: Vec::new(),
            description: "Flat list of columns for single-table reports".to_string(),
            syntax: "columns {\n    column(${1:name}; ${2:name});\n}".to_string(),
            arg_specs: Vec::new(),
            properties: Vec::new(),
            child_blocks: vec!["column".to_string()],
            triggers: Vec::new(),
            is_procedural: false,
        },
        BlockSchema {
            kind: "requestpage".to_string(),
            aliases: vec!["requestPage".to_string()],
            description: "Interactive filter and parameter dialog shown before running the report".to_string(),
            syntax: "requestpage {\n    saveValues = true;\n    layout {\n        $0\n    }\n}".to_string(),
            arg_specs: Vec::new(),
            properties: vec![
                prop("saveValues", "bool", "Persist user-entered parameter values").aliases(&["save_values"]),
                prop("caption", "string", "Request page title"),
            ],
            child_blocks: vec!["layout".to_string(), "actions".to_string()],
            triggers: Vec::new(),
            is_procedural: false,
        },
        BlockSchema {
            kind: "rendering".to_string(),
            aliases: vec!["layouts".to_string()],
            description: "Report output layouts (BosLayout, WordTemplate, ExcelTemplate, AutoLayout)".to_string(),
            syntax: "rendering {\n    layout(${1:DefaultLayout}) {\n        type = BosLayout;\n        $0\n    }\n}".to_string(),
            arg_specs: Vec::new(),
            properties: Vec::new(),
            child_blocks: vec!["layout".to_string()],
            triggers: Vec::new(),
            is_procedural: false,
        },
        BlockSchema {
            kind: "layout".to_string(),
            aliases: Vec::new(),
            description: "Single report rendering layout definition".to_string(),
            syntax: "layout(${1:Default}) {\n    type = ${2|BosLayout,WordTemplate,ExcelTemplate,AutoLayout|};\n    bands {\n        $0\n    }\n}".to_string(),
            arg_specs: vec![arg("name", "ident", None, true)],
            properties: vec![
                enum_prop("type", "reportLayoutTypes", "Layout engine type", false),
                prop("caption", "string", "Display name in layout selector"),
                prop("templatePath", "string", "Relative path to Word/Excel template"),
                prop("isDefault", "bool", "Mark as default layout"),
            ],
            child_blocks: vec!["bands".to_string(), "band".to_string()],
            triggers: Vec::new(),
            is_procedural: false,
        },
        BlockSchema {
            kind: "bands".to_string(),
            aliases: vec!["sections".to_string()],
            description: "Container of banded print sections".to_string(),
            syntax: "bands {\n    band(Detail) {\n        $0\n    }\n}".to_string(),
            arg_specs: Vec::new(),
            properties: Vec::new(),
            child_blocks: std::iter::once("band")
                .chain(ReportBandType::ALL.iter().map(|b| b.as_str()))
                .map(str::to_string)
                .collect(),
            triggers: Vec::new(),
            is_procedural: false,
        },
        BlockSchema {
            kind: "band".to_string(),
            aliases: ReportBandType::ALL.iter().map(|b| b.as_str().to_string()).collect(),
            description: "Banded print section (ReportHeader, PageHeader, Detail, GroupFooter, ...)".to_string(),
            syntax: "band(${1|ReportHeader,PageHeader,GroupHeader,Detail,GroupFooter,ReportSummary,PageFooter,Watermark|}) {\n    $0\n}".to_string(),
            arg_specs: vec![arg("bandType", "enum", Some("reportBandTypes"), true)],
            properties: report_band_props,
            child_blocks: ReportControlKind::ALL.iter().map(|c| c.as_str().to_string()).collect(),
            triggers: Vec::new(),
            is_procedural: false,
        },
        BlockSchema {
            kind: "textbox".to_string(),
            aliases: ReportControlKind::ALL.iter().filter(|k| **k != ReportControlKind::Textbox).map(|c| c.as_str().to_string()).collect(),
            description: "Report band visual control".to_string(),
            syntax: "textbox(${1:FieldCtrl}) {\n    sourceExpr = ${2:fieldName};\n}".to_string(),
            arg_specs: vec![arg("name", "ident", None, true)],
            properties: report_ctrl_props,
            child_blocks: Vec::new(),
            triggers: Vec::new(),
            is_procedural: false,
        },
    ];

    let navmenu_item_props = vec![
        prop("caption", "string", "Menu item display label").aliases(&["label"]),
        prop("icon", "icon", "Lucide icon name"),
        prop("page", "page", "Target BOS Page opened when clicked"),
        prop("action", "string", "Named studio/system action"),
        prop("codeunit", "codeunit", "Codeunit invoked when clicked"),
        prop("method", "codeunit_method", "Codeunit procedure executed when clicked"),
        enum_prop("targetType", "navTargetTypes", "Navigation click target kind", true).aliases(&["target_type"]),
        prop("actionScript", "string", "Inline BOS-Script executed on click").aliases(&["action_script"]),
        prop("shortcut", "string", "Keyboard shortcut hint"),
        prop("badge", "string", "Badge text or field binding").aliases(&["badgeField"]),
        enum_prop("badgeType", "navBadgeTypes", "Badge evaluation mode", true).aliases(&["badge_type"]),
        prop("badgeCodeunit", "codeunit", "Codeunit returning live badge count").aliases(&["badge_codeunit"]),
        prop("badgeMethod", "codeunit_method", "Method returning live badge count").aliases(&["badge_method"]),
        prop("badgeScript", "string", "Inline badge calculation script").aliases(&["badge_script"]),
        prop("style", "string", "Custom Tailwind/token style expression"),
        prop("styleHover", "string", "Hover style override").aliases(&["style_hover"]),
        prop("styleActive", "string", "Active-state style override").aliases(&["style_active"]),
        prop("badgeStyle", "string", "Badge pill style").aliases(&["badge_style"]),
        prop("iconColor", "string", "Icon color override").aliases(&["icon_color"]),
        enum_prop("iconSize", "iconSizes", "Icon size", true).aliases(&["icon_size"]),
        prop("iconEffect", "string", "Icon hover/active animation").aliases(&["icon_effect"]),
    ];

    vec![
        MetaObjectSchema {
            kind: "table".to_string(),
            aliases: Vec::new(),
            label: "Table".to_string(),
            description: "Declares a physical PostgreSQL entity table with FlowFields, keys, and relations".to_string(),
            extension: false,
            header_clauses: Vec::new(),
            canonical_assign: "=".to_string(),
            properties: table_props.clone(),
            blocks: table_blocks.clone(),
            triggers: table_triggers.clone(),
            is_procedural_body: false,
        },
        MetaObjectSchema {
            kind: "tableextension".to_string(),
            aliases: Vec::new(),
            label: "Table Extension".to_string(),
            description: "Non-invasively appends columns, keys, and triggers to an existing base table".to_string(),
            extension: true,
            header_clauses: vec![clause("extends", "table", false)],
            canonical_assign: "=".to_string(),
            properties: Vec::new(),
            blocks: table_blocks,
            triggers: table_triggers,
            is_procedural_body: false,
        },
        MetaObjectSchema {
            kind: "tablelogic".to_string(),
            aliases: Vec::new(),
            label: "TableLogic".to_string(),
            description: "Holds field validations, lifecycle triggers, and record methods for a table".to_string(),
            extension: false,
            header_clauses: vec![clause("for", "table", false)],
            canonical_assign: "=".to_string(),
            properties: Vec::new(),
            blocks: Vec::new(),
            triggers: vec![
                trig("validate", "validate fieldName(val) { ... }", "Field-level validation trigger"),
                trig("onInsert", "onInsert(rec, ctx) { ... }", "Pre-insert row trigger"),
                trig("onModify", "onModify(rec, xRec, ctx) { ... }", "Pre-modify row trigger"),
                trig("onDelete", "onDelete(rec, ctx) { ... }", "Pre-delete row trigger"),
                trig("onRename", "onRename(rec, xRec, ctx) { ... }", "Pre-rename key trigger"),
                trig("beforeInsert", "beforeInsert(rec, ctx) { ... }", "Pre-insert hook"),
                trig("afterInsert", "afterInsert(rec, ctx) { ... }", "Post-insert hook"),
                trig("beforeModify", "beforeModify(rec, xRec, ctx) { ... }", "Pre-modify hook"),
                trig("afterModify", "afterModify(rec, xRec, ctx) { ... }", "Post-modify hook"),
                trig("beforeDelete", "beforeDelete(rec, ctx) { ... }", "Pre-delete hook"),
                trig("afterDelete", "afterDelete(rec, ctx) { ... }", "Post-delete hook"),
            ],
            is_procedural_body: true,
        },
        MetaObjectSchema {
            kind: "tablelogicextension".to_string(),
            aliases: Vec::new(),
            label: "TableLogic Extension".to_string(),
            description: "Extends validations, triggers, and methods on an existing table".to_string(),
            extension: true,
            header_clauses: vec![clause("extends", "table", false), clause("for", "table", false)],
            canonical_assign: "=".to_string(),
            properties: Vec::new(),
            blocks: Vec::new(),
            triggers: vec![
                trig("validate", "validate fieldName(val) { ... }", "Field validation extension"),
                trig("onInsert", "onInsert(rec, ctx) { ... }", "Pre-insert trigger extension"),
                trig("onModify", "onModify(rec, xRec, ctx) { ... }", "Pre-modify trigger extension"),
                trig("onDelete", "onDelete(rec, ctx) { ... }", "Pre-delete trigger extension"),
            ],
            is_procedural_body: true,
        },
        MetaObjectSchema {
            kind: "statemachine".to_string(),
            aliases: Vec::new(),
            label: "State Machine".to_string(),
            description: "Deterministic finite-state workflow governing a table status field".to_string(),
            extension: false,
            header_clauses: vec![clause("for", "table", true)],
            canonical_assign: "=".to_string(),
            properties: vec![
                prop("initialState", "state", "Name of the initial state").aliases(&["initial"]).quoted(false),
                prop("states", "state_list", "Inline list of state identifiers [Draft, Released]").quoted(false),
            ],
            blocks: sm_blocks.clone(),
            triggers: Vec::new(),
            is_procedural_body: false,
        },
        MetaObjectSchema {
            kind: "statemachineextension".to_string(),
            aliases: Vec::new(),
            label: "State Machine Extension".to_string(),
            description: "Appends new states and transitions to an existing state machine".to_string(),
            extension: true,
            header_clauses: vec![clause("extends", "statemachine", false)],
            canonical_assign: "=".to_string(),
            properties: vec![
                prop("states", "state_list", "Inline list of added states").quoted(false),
            ],
            blocks: sm_blocks,
            triggers: Vec::new(),
            is_procedural_body: false,
        },
        MetaObjectSchema {
            kind: "codeunit".to_string(),
            aliases: Vec::new(),
            label: "Codeunit".to_string(),
            description: "Transactional domain service procedures, events, and @pushdown/@wasm routines".to_string(),
            extension: false,
            header_clauses: vec![
                clause("for", "table", false),
                clause("implements", "interface", false),
            ],
            canonical_assign: "=".to_string(),
            properties: vec![
                prop("tableNo", "table", "Binds this codeunit to a source table").quoted(false),
            ],
            blocks: Vec::new(),
            triggers: Vec::new(),
            is_procedural_body: true,
        },
        MetaObjectSchema {
            kind: "interface".to_string(),
            aliases: Vec::new(),
            label: "Interface".to_string(),
            description: "Polymorphic procedure contract implemented by Codeunits".to_string(),
            extension: false,
            header_clauses: Vec::new(),
            canonical_assign: "=".to_string(),
            properties: Vec::new(),
            blocks: Vec::new(),
            triggers: Vec::new(),
            is_procedural_body: false,
        },
        MetaObjectSchema {
            kind: "enum".to_string(),
            aliases: Vec::new(),
            label: "Enum".to_string(),
            description: "Strongly-typed domain enumeration optionally bound to an interface".to_string(),
            extension: false,
            header_clauses: vec![clause("implements", "interface", false)],
            canonical_assign: "=".to_string(),
            properties: vec![
                prop("extensible", "bool", "Allow enumextension packages to append values"),
                prop("caption", "string", "Display label for the enum"),
                prop("description", "string", "Documentation description"),
            ],
            blocks: vec![BlockSchema {
                kind: "value".to_string(),
                aliases: Vec::new(),
                description: "Declares an enumeration member value(ordinal, Name)".to_string(),
                syntax: "value(${1:0}, ${2:MemberName});".to_string(),
                arg_specs: vec![
                    arg("ordinal", "int", None, false),
                    arg("name", "ident", None, true),
                ],
                properties: Vec::new(),
                child_blocks: Vec::new(),
                triggers: Vec::new(),
                is_procedural: false,
            }],
            triggers: Vec::new(),
            is_procedural_body: false,
        },
        MetaObjectSchema {
            kind: "enumextension".to_string(),
            aliases: Vec::new(),
            label: "Enum Extension".to_string(),
            description: "Appends new values to an extensible enum".to_string(),
            extension: true,
            header_clauses: vec![clause("extends", "enum", false)],
            canonical_assign: "=".to_string(),
            properties: Vec::new(),
            blocks: vec![BlockSchema {
                kind: "value".to_string(),
                aliases: Vec::new(),
                description: "Appends an enumeration member".to_string(),
                syntax: "value(${1:10}, ${2:CustomValue});".to_string(),
                arg_specs: vec![
                    arg("ordinal", "int", None, false),
                    arg("name", "ident", None, true),
                ],
                properties: Vec::new(),
                child_blocks: Vec::new(),
                triggers: Vec::new(),
                is_procedural: false,
            }],
            triggers: Vec::new(),
            is_procedural_body: false,
        },
        MetaObjectSchema {
            kind: "permissionset".to_string(),
            aliases: Vec::new(),
            label: "Permission Set".to_string(),
            description: "Role-Based Access Control (RIMD), row-level filters, and execute grants".to_string(),
            extension: false,
            header_clauses: Vec::new(),
            canonical_assign: "=".to_string(),
            properties: vec![
                prop("caption", "string", "Display name for this permission set"),
                prop("tabledata", "permission_flags", "Grant RIMD permissions: tabledata Table = RIMD;").quoted(false),
                prop("execute", "codeunit_list", "Array of executable codeunits [CodeunitA, CodeunitB]").quoted(false),
            ],
            blocks: vec![BlockSchema {
                kind: "permissions".to_string(),
                aliases: Vec::new(),
                description: "Detailed per-table RIMD grants with RLS where filter and exclude fields".to_string(),
                syntax: "permissions = {\n    ${1:TableName} = ${2|RIMD,R,RI,RIM,RM,RD|} {\n        exclude = [${3:secret_field}];\n    }\n};".to_string(),
                arg_specs: Vec::new(),
                properties: vec![
                    prop("exclude", "table_field_list", "Fields hidden from users with this role").aliases(&["excludeFields"]).quoted(false),
                    prop("where", "expr", "Row-level security predicate").quoted(false),
                ],
                child_blocks: Vec::new(),
                triggers: Vec::new(),
                is_procedural: false,
            }],
            triggers: Vec::new(),
            is_procedural_body: false,
        },
        MetaObjectSchema {
            kind: "view".to_string(),
            aliases: Vec::new(),
            label: "View".to_string(),
            description: "Declarative PostgreSQL SQL view (regular or materialized)".to_string(),
            extension: false,
            header_clauses: Vec::new(),
            canonical_assign: "=".to_string(),
            properties: vec![
                prop("materialized", "bool", "Create a PostgreSQL MATERIALIZED VIEW"),
                prop("refreshInterval", "string", "Refresh schedule interval for materialized views"),
                prop("select", "table_field_list", "Columns projected by the view").quoted(false),
                prop("from", "table", "Primary source table").quoted(false),
                prop("where", "expr", "SQL WHERE predicate").quoted(false),
            ],
            blocks: vec![
                BlockSchema {
                    kind: "leftJoin".to_string(),
                    aliases: vec!["innerJoin".to_string()],
                    description: "Join another table into the view".to_string(),
                    syntax: "leftJoin ${1:TargetTable} (${2:source.id == target.id});".to_string(),
                    arg_specs: Vec::new(),
                    properties: Vec::new(),
                    child_blocks: Vec::new(),
                    triggers: Vec::new(),
                    is_procedural: false,
                },
            ],
            triggers: Vec::new(),
            is_procedural_body: false,
        },
        MetaObjectSchema {
            kind: "query".to_string(),
            aliases: Vec::new(),
            label: "Query".to_string(),
            description: "Multi-table analytical join, grouping, and aggregation projection".to_string(),
            extension: false,
            header_clauses: Vec::new(),
            canonical_assign: "=".to_string(),
            properties: vec![
                prop("caption", "string", "Display title of the query"),
                prop("sourceTable", "table", "Root table for shorthand query columns").aliases(&["source_table"]).quoted(false),
            ],
            blocks: vec![
                BlockSchema {
                    kind: "elements".to_string(),
                    aliases: Vec::new(),
                    description: "Root container of joined dataitem blocks".to_string(),
                    syntax: "elements {\n    dataitem(${1:Root}; ${2:Table}) {\n        $0\n    }\n}".to_string(),
                    arg_specs: Vec::new(),
                    properties: Vec::new(),
                    child_blocks: vec!["dataitem".to_string()],
                    triggers: Vec::new(),
                    is_procedural: false,
                },
                BlockSchema {
                    kind: "dataitem".to_string(),
                    aliases: Vec::new(),
                    description: "Joined table node inside a query".to_string(),
                    syntax: "dataitem(${1:Lines}; ${2:Table}) {\n    column(${3:id}; ${4:id});\n}".to_string(),
                    arg_specs: vec![
                        arg("name", "ident", None, true),
                        arg("table", "table", None, true),
                    ],
                    properties: vec![
                        prop("where", "expr", "Filter predicate on this dataitem").quoted(false),
                    ],
                    child_blocks: vec!["column".to_string(), "dataitem".to_string()],
                    triggers: Vec::new(),
                    is_procedural: false,
                },
                BlockSchema {
                    kind: "columns".to_string(),
                    aliases: Vec::new(),
                    description: "Flat column projection list".to_string(),
                    syntax: "columns {\n    column(${1:name}, ${2:name});\n}".to_string(),
                    arg_specs: Vec::new(),
                    properties: Vec::new(),
                    child_blocks: vec!["column".to_string()],
                    triggers: Vec::new(),
                    is_procedural: false,
                },
                BlockSchema {
                    kind: "column".to_string(),
                    aliases: Vec::new(),
                    description: "Query column projection with optional aggregation".to_string(),
                    syntax: "column(${1:colName}; ${2:fieldName}) {}".to_string(),
                    arg_specs: vec![
                        arg("name", "ident", None, true),
                        arg("sourceField", "table_field", None, true),
                        arg("aggregation", "enum", Some("aggregations"), false),
                    ],
                    properties: Vec::new(),
                    child_blocks: Vec::new(),
                    triggers: Vec::new(),
                    is_procedural: false,
                },
            ],
            triggers: Vec::new(),
            is_procedural_body: false,
        },
        MetaObjectSchema {
            kind: "page".to_string(),
            aliases: Vec::new(),
            label: "Page".to_string(),
            description: "Declarative UI layout compiled into Page IR v2 and Svelte 5 runes".to_string(),
            extension: false,
            header_clauses: vec![clause("for", "table", false)],
            canonical_assign: "=".to_string(),
            properties: page_properties(false),
            blocks: page_blocks(false),
            triggers: page_triggers(),
            is_procedural_body: false,
        },
        MetaObjectSchema {
            kind: "pageextension".to_string(),
            aliases: Vec::new(),
            label: "Page Extension".to_string(),
            description: "Non-invasively extends an existing Page with fields, groups, and actions".to_string(),
            extension: true,
            header_clauses: vec![clause("extends", "page", false), clause("for", "page", false)],
            canonical_assign: "=".to_string(),
            properties: page_properties(true),
            blocks: page_blocks(true),
            triggers: page_triggers(),
            is_procedural_body: false,
        },
        MetaObjectSchema {
            kind: "navmenu".to_string(),
            aliases: vec!["menu".to_string()],
            label: "NavMenu".to_string(),
            description: "Role-tailored workspace navigation tree".to_string(),
            extension: false,
            header_clauses: Vec::new(),
            canonical_assign: "=".to_string(),
            properties: vec![
                prop("caption", "string", "Workspace navigation title").aliases(&["label"]),
                prop("role", "string", "Target security role code e.g. \"SUPER\""),
            ],
            blocks: vec![
                BlockSchema {
                    kind: "group".to_string(),
                    aliases: vec!["section".to_string()],
                    description: "Collapsible navigation menu group".to_string(),
                    syntax: "group(${1:Operations}) {\n    caption = \"${2:Operations}\";\n    $0\n}".to_string(),
                    arg_specs: vec![arg("name", "ident", None, true)],
                    properties: navmenu_item_props.clone(),
                    child_blocks: vec!["item".to_string(), "group".to_string()],
                    triggers: Vec::new(),
                    is_procedural: false,
                },
                BlockSchema {
                    kind: "item".to_string(),
                    aliases: Vec::new(),
                    description: "Clickable navigation menu entry".to_string(),
                    syntax: "item(${1:Entry}) {\n    caption = \"${2:Label}\";\n    page = \"${3:PageName}\";\n    icon = \"${4:FileText}\";\n}".to_string(),
                    arg_specs: vec![arg("name", "ident", None, true)],
                    properties: navmenu_item_props,
                    child_blocks: vec!["item".to_string()],
                    triggers: Vec::new(),
                    is_procedural: false,
                },
            ],
            triggers: Vec::new(),
            is_procedural_body: false,
        },
        MetaObjectSchema {
            kind: "report".to_string(),
            aliases: Vec::new(),
            label: "Report".to_string(),
            description: "Structured document/analytical report with DataItems, Request Page, and Layouts".to_string(),
            extension: false,
            header_clauses: vec![clause("for", "table", false)],
            canonical_assign: "=".to_string(),
            properties: vec![
                prop("caption", "string", "Report display title"),
                prop("sourceTable", "table", "Primary dataset table for flat reports").aliases(&["source_table", "dataset"]).quoted(false),
                enum_prop("usageCategory", "reportUsageCategories", "Report navigation category", false),
                prop("defaultLayout", "string", "Name of the default layout to render"),
                prop("processingOnly", "bool", "Execute batch processing without rendering a visual layout"),
                prop("wordMergeDataItem", "ident", "DataItem boundary for Word .docx mail-merge").quoted(false),
                prop("excelMergeDataItem", "ident", "DataItem sheet boundary for Excel .xlsx export").quoted(false),
                enum_prop("previewMode", "reportPreviewModes", "Initial report viewer display mode", false),
            ],
            blocks: report_blocks.clone(),
            triggers: vec![
                trig("onInitReport", "onInitReport(ctx) { ... }", "Runs when initializing the report"),
                trig("onPreReport", "onPreReport(ctx) { ... }", "Runs before executing report dataitems"),
                trig("onPostReport", "onPostReport(ctx) { ... }", "Runs after all dataitems complete"),
            ],
            is_procedural_body: false,
        },
        MetaObjectSchema {
            kind: "reportextension".to_string(),
            aliases: Vec::new(),
            label: "Report Extension".to_string(),
            description: "Adds parameters, dataset columns/items, and rendering layouts to an existing Report".to_string(),
            extension: true,
            header_clauses: vec![clause("extends", "report", false), clause("for", "report", false)],
            canonical_assign: "=".to_string(),
            properties: Vec::new(),
            blocks: report_blocks,
            triggers: vec![
                trig("onPreReport", "onPreReport(ctx) { ... }", "Pre-report extension hook"),
                trig("onPostReport", "onPostReport(ctx) { ... }", "Post-report extension hook"),
            ],
            is_procedural_body: false,
        },
        MetaObjectSchema {
            kind: "custommetadata".to_string(),
            aliases: Vec::new(),
            label: "Custom Metadata".to_string(),
            description: "Deployable typed configuration schema and seeded records".to_string(),
            extension: false,
            header_clauses: Vec::new(),
            canonical_assign: "=".to_string(),
            properties: vec![prop("caption", "string", "Display label for this custom metadata type")],
            blocks: vec![BlockSchema {
                kind: "record".to_string(),
                aliases: Vec::new(),
                description: "Seeded configuration record instance".to_string(),
                syntax: "record(${1:Default}) {\n    $0\n}".to_string(),
                arg_specs: vec![arg("name", "ident", None, true)],
                properties: Vec::new(),
                child_blocks: Vec::new(),
                triggers: Vec::new(),
                is_procedural: false,
            }],
            triggers: Vec::new(),
            is_procedural_body: false,
        },
        MetaObjectSchema {
            kind: "job".to_string(),
            aliases: Vec::new(),
            label: "Job".to_string(),
            description: "Scheduled background cron job invoking a Codeunit procedure".to_string(),
            extension: false,
            header_clauses: Vec::new(),
            canonical_assign: "=".to_string(),
            properties: vec![
                prop("description", "string", "Human-readable description of the scheduled job").aliases(&["caption"]),
                prop("cron", "string", "5-field cron expression (e.g. \"0 * * * *\")").aliases(&["schedule"]),
                prop("codeunit", "codeunit", "Target Codeunit name"),
                prop("procedure", "codeunit_method", "Procedure on the Codeunit to invoke").aliases(&["action"]),
                prop("timeoutSeconds", "int", "Maximum execution timeout in seconds").aliases(&["timeout"]),
                prop("enabled", "bool", "Enable or pause recurring execution").aliases(&["active"]),
            ],
            blocks: Vec::new(),
            triggers: Vec::new(),
            is_procedural_body: false,
        },
        MetaObjectSchema {
            kind: "wasmplugin".to_string(),
            aliases: Vec::new(),
            label: "Wasm Plugin".to_string(),
            description: "Sandboxed WebAssembly compute module loaded by Wasmtime".to_string(),
            extension: false,
            header_clauses: Vec::new(),
            canonical_assign: "=".to_string(),
            properties: vec![
                prop("description", "string", "Plugin description").aliases(&["caption"]),
                prop("path", "string", "Relative path to the compiled .wasm artifact").aliases(&["file"]),
                prop("memoryLimitMb", "int", "Linear memory cap in MB").aliases(&["memoryLimit"]),
                prop("allowedHosts", "string", "Comma-separated allowed outbound hosts"),
                prop("exports", "string", "Comma-separated exported WASM function names"),
            ],
            blocks: Vec::new(),
            triggers: Vec::new(),
            is_procedural_body: false,
        },
    ]
}

fn build_decorators() -> Vec<DecoratorSchema> {
    let dec = |name: &str, snippet: &str, desc: &str, targets: &[&str]| DecoratorSchema {
        name: name.to_string(),
        snippet: snippet.to_string(),
        description: desc.to_string(),
        targets: targets.iter().map(|s| (*s).to_string()).collect(),
    };
    vec![
        dec("@businessEvent", "@businessEvent", "Publishes procedure execution as a domain Business Event", &["codeunit"]),
        dec("@integrationEvent", "@integrationEvent(${1:false}, ${2:false})", "Marks procedure as an external Integration Event hook", &["codeunit"]),
        dec("@subscribeEvent", "@subscribeEvent(${1:Publisher}, \"${2:eventName}\")", "Subscribes procedure to an event emitted by another object", &["codeunit"]),
        dec("@pushdown", "@pushdown", "Compiles procedure directly into a PostgreSQL PL/pgSQL routine (BOS-AMDP)", &["codeunit"]),
        dec("@amdp", "@amdp", "Alias for @pushdown (in-database PL/pgSQL execution)", &["codeunit"]),
        dec("@wasm", "@wasm", "Compiles numeric kernel procedure to native WebAssembly", &["codeunit"]),
        dec("@exposed", "@exposed", "Exposes Codeunit methods for external/API invocation", &["codeunit"]),
        dec("@transactional", "@transactional", "Enforces ACID savepoint wrapping around the procedure", &["codeunit"]),
    ]
}

fn build_expr_functions() -> Vec<ExprFunctionSchema> {
    let fx = |name: &str, min_args: usize, max_args: usize, signature: &str, description: &str| ExprFunctionSchema {
        name: name.to_string(),
        min_args,
        max_args,
        signature: signature.to_string(),
        description: description.to_string(),
    };
    vec![
        fx("isEmpty", 1, 1, "isEmpty(${1:val})", "True when null, empty string, or empty list"),
        fx("isNotEmpty", 1, 1, "isNotEmpty(${1:val})", "True when value is non-empty"),
        fx("today", 0, 0, "today()", "Current date string (YYYY-MM-DD)"),
        fx("now", 0, 0, "now()", "Current UTC ISO-8601 timestamp"),
        fx("workDate", 0, 0, "workDate()", "Active session work date"),
        fx("len", 1, 1, "len(${1:val})", "Length of a string or array"),
        fx("lower", 1, 1, "lower(${1:text})", "Convert text to lowercase"),
        fx("upper", 1, 1, "upper(${1:text})", "Convert text to uppercase"),
        fx("trim", 1, 1, "trim(${1:text})", "Strip leading and trailing whitespace"),
        fx("contains", 2, 2, "contains(${1:haystack}, ${2:needle})", "True when haystack contains needle"),
        fx("startsWith", 2, 2, "startsWith(${1:text}, ${2:prefix})", "True when text starts with prefix"),
        fx("endsWith", 2, 2, "endsWith(${1:text}, ${2:suffix})", "True when text ends with suffix"),
        fx("round", 1, 2, "round(${1:num}, ${2:2})", "Round decimal value to optional scale"),
        fx("abs", 1, 1, "abs(${1:num})", "Absolute numeric value"),
        fx("min", 2, 8, "min(${1:a}, ${2:b})", "Minimum of 2..8 values"),
        fx("max", 2, 8, "max(${1:a}, ${2:b})", "Maximum of 2..8 values"),
        fx("coalesce", 1, 8, "coalesce(${1:a}, ${2:b})", "First non-null argument"),
    ]
}

static DSL_SCHEMA_CACHE: std::sync::OnceLock<DslSchemaSpec> = std::sync::OnceLock::new();

/// Returns a cached reference to the complete compiler-backed DSL schema covering all 21 BOS meta-objects.
pub fn dsl_schema_ref() -> &'static DslSchemaSpec {
    DSL_SCHEMA_CACHE.get_or_init(|| DslSchemaSpec {
        schema_version: DSL_SCHEMA_VERSION,
        enums: build_enums(),
        page_type_allowed_controls: build_page_type_allowed_controls(),
        meta_objects: build_meta_objects(),
        field_types: field_types(),
        field_modifiers: table_field_properties(),
        decorators: build_decorators(),
        client_expr_functions: build_expr_functions(),
    })
}

/// Returns the complete compiler-backed DSL schema covering all 21 BOS meta-objects.
pub fn dsl_schema() -> DslSchemaSpec {
    dsl_schema_ref().clone()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object_kinds;

    #[test]
    fn dsl_schema_covers_all_object_kinds_and_enums() {
        let schema = dsl_schema();
        let kinds = object_kinds();
        assert_eq!(schema.meta_objects.len(), kinds.kinds.len());
        for spec in &kinds.kinds {
            assert!(
                schema.meta_objects.iter().any(|m| m.kind == spec.id),
                "dsl_schema missing meta-object '{}'",
                spec.id
            );
        }
        assert_eq!(schema.enums.get("pageTypes").map(|v| v.len()), Some(PageType::ALL.len()));
        assert_eq!(schema.enums.get("tableTypes").map(|v| v.len()), Some(TableTypeIR::ALL.len()));
        assert_eq!(
            schema.enums.get("dataClassifications").map(|v| v.len()),
            Some(DataClassificationIR::ALL.len())
        );
        assert_eq!(
            schema.enums.get("fieldControls").map(|v| v.len()),
            Some(FieldControl::ALL.len())
        );
        assert_eq!(
            schema.enums.get("colorTokens").map(|v| v.len()),
            Some(ColorToken::ALL.len())
        );
        assert_eq!(
            schema.page_type_allowed_controls.len(),
            PageType::ALL.len()
        );
        // Card disallows repeater; List allows repeater
        assert!(!schema.page_type_allowed_controls["Card"].iter().any(|c| c == "repeater"));
        assert!(schema.page_type_allowed_controls["List"].iter().any(|c| c == "repeater"));

        let json = serde_json::to_value(&schema).expect("dsl_schema must serialize");
        assert!(json["metaObjects"].is_array());
        assert!(json["enums"]["pageTypes"].is_array());
    }
}
