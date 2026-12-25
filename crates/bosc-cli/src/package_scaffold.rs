//! `bosc package new` templates (empty | vertical | extension).
use anyhow::{bail, Context, Result};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackageTemplate {
    Empty,
    Vertical,
    Extension,
    Document,
    Factbox,
    Wizard,
    Report,
}

impl PackageTemplate {
    pub fn parse(s: &str) -> Result<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "empty" => Ok(Self::Empty),
            "vertical" => Ok(Self::Vertical),
            "extension" | "ext" => Ok(Self::Extension),
            "document" | "document+posting" | "posting" => Ok(Self::Document),
            "factbox" | "list+card+factbox" | "listcard" => Ok(Self::Factbox),
            "wizard" | "setup-wizard" | "setup_wizard" => Ok(Self::Wizard),
            "report" | "report-sample" => Ok(Self::Report),
            other => bail!(
                "Unknown template '{}'. Use empty | vertical | extension | document | factbox | wizard | report.",
                other
            ),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Empty => "empty",
            Self::Vertical => "vertical",
            Self::Extension => "extension",
            Self::Document => "document",
            Self::Factbox => "factbox",
            Self::Wizard => "wizard",
            Self::Report => "report",
        }
    }
}

/// Derive a PascalCase module prefix from a package id (`demo.foo` → `Foo`, `hello` → `Hello`).
pub fn module_prefix(package_id: &str) -> String {
    let last = package_id
        .split('.')
        .filter(|s| !s.is_empty())
        .last()
        .unwrap_or("App");
    let mut out = String::new();
    let mut cap = true;
    for ch in last.chars() {
        if ch == '_' || ch == '-' {
            cap = true;
            continue;
        }
        if cap {
            out.extend(ch.to_uppercase());
            cap = false;
        } else {
            out.push(ch);
        }
    }
    if out.is_empty() {
        "App".to_string()
    } else {
        out
    }
}

/// Host targets for `--template extension`: `Table` or `Table,Page`.
#[derive(Debug, Clone)]
pub struct ExtensionHosts {
    pub table: String,
    pub page: String,
    pub host_package: String,
}

impl ExtensionHosts {
    pub fn parse(extends: Option<&str>) -> Self {
        let raw = extends.map(str::trim).filter(|s| !s.is_empty());
        let (table, page) = match raw {
            None => ("HelloItem".to_string(), "HelloItemCard".to_string()),
            Some(s) => {
                let mut parts = s.split(',').map(|p| p.trim()).filter(|p| !p.is_empty());
                let table = parts
                    .next()
                    .unwrap_or("HelloItem")
                    .to_string();
                let page = parts
                    .next()
                    .map(|p| p.to_string())
                    .unwrap_or_else(|| format!("{table}Card"));
                (table, page)
            }
        };
        let host_package = if table.starts_with("Hello") {
            "hello".to_string()
        } else {
            "bos.core".to_string()
        };
        Self {
            table,
            page,
            host_package,
        }
    }
}

pub fn scaffold_package(
    package_id: &str,
    template: PackageTemplate,
    output_dir: &Path,
    force: bool,
    extends: Option<&str>,
) -> Result<PathBuf> {
    if package_id.trim().is_empty() || package_id.contains(['/', '\\', ' ']) {
        bail!("package_id must be a dotted id like 'demo.foo' (no spaces or path separators)");
    }
    let dest = if output_dir.as_os_str().is_empty() {
        PathBuf::from("packages").join(package_id)
    } else {
        output_dir.to_path_buf()
    };
    if dest.exists() {
        let has_files = fs::read_dir(&dest)
            .map(|mut d| d.next().is_some())
            .unwrap_or(false);
        if has_files && !force {
            bail!(
                "Directory '{}' already exists. Pass --force to overwrite scaffold files.",
                dest.display()
            );
        }
    }
    fs::create_dir_all(&dest)
        .with_context(|| format!("Failed to create '{}'", dest.display()))?;

    let prefix = module_prefix(package_id);
    let display_name = package_id.replace('.', " ");
    let hosts = ExtensionHosts::parse(extends);
    let deps = if template == PackageTemplate::Extension && hosts.host_package != "bos.core" {
        format!(r#"["bos.core", "{}"]"#, hosts.host_package)
    } else {
        r#"["bos.core"]"#.to_string()
    };
    let bos_json = format!(
        r#"{{
  "package_id": "{id}",
  "name": "{name}",
  "version": "1.0.0",
  "publisher": "BOS",
  "dependencies": {deps}
}}
"#,
        id = package_id,
        name = title_case(&display_name),
        deps = deps,
    );
    fs::write(dest.join("bos.json"), bos_json)?;

    let source = match template {
        PackageTemplate::Empty => empty_template(&prefix),
        PackageTemplate::Vertical => vertical_template(&prefix),
        PackageTemplate::Extension => extension_template(&prefix, &hosts),
        PackageTemplate::Document => document_template(&prefix),
        PackageTemplate::Factbox => factbox_template(&prefix),
        PackageTemplate::Wizard => wizard_template(&prefix),
        PackageTemplate::Report => report_template(&prefix),
    };
    let bos_name = format!("{}.bos", package_id.rsplit('.').next().unwrap_or("app"));
    fs::write(dest.join(&bos_name), source)?;

    println!(
        "✓ Created {} package at {} (template={})",
        package_id,
        dest.display(),
        template.as_str()
    );
    if template == PackageTemplate::Extension {
        println!(
            "  Extends table '{}' page '{}' (host package '{}')",
            hosts.table, hosts.page, hosts.host_package
        );
    }
    println!("  Next: bosc check {} && bosc package build {}", dest.display(), dest.display());
    Ok(dest)
}

fn title_case(s: &str) -> String {
    s.split_whitespace()
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                None => String::new(),
                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn empty_template(prefix: &str) -> String {
    format!(
        r#"// Scaffolded by `bosc package new` (empty)
table {p}Setup {{
    caption = "{p} Setup";
    tableType = Setup;
    dataPerCompany = false;

    primaryKeyCode: String(10) {{
        caption = "Primary Key";
        default = "PRIMARY";
        notNull = true;
    }};

    primaryKey(primaryKeyCode);
}}

page {p}SetupCard for {p}Setup {{
    pageType = Card;
    caption = "{p} Setup";
    insertAllowed = false;
    deleteAllowed = false;

    layout {{
        area(Content) {{
            group(General) {{ caption = "General"; }}
            group(Policies) {{ caption = "Policies"; }}
            group(Defaults) {{ caption = "Defaults"; }}
            group(Numbering) {{ caption = "Numbering"; }}
        }}
    }}
}}

permissionset {p}User {{
    caption = "{p} User";
    permissions = {{
        {p}Setup = R;
    }};
}}
"#,
        p = prefix
    )
}

fn vertical_template(prefix: &str) -> String {
    format!(
        r#"// Scaffolded by `bosc package new` (vertical)
table {p}Setup {{
    caption = "{p} Setup";
    tableType = Setup;
    dataPerCompany = false;

    primaryKeyCode: String(10) {{
        caption = "Primary Key";
        default = "PRIMARY";
        notNull = true;
    }};
    defaultNote: String(100) {{
        caption = "Default Note";
        default = "Ready";
    }};

    primaryKey(primaryKeyCode);
}}

page {p}SetupCard for {p}Setup {{
    pageType = Card;
    caption = "{p} Setup";
    insertAllowed = false;
    deleteAllowed = false;

    layout {{
        area(Content) {{
            group(General) {{
                caption = "General";
                field(defaultNote);
            }}
            group(Policies) {{ caption = "Policies"; }}
            group(Defaults) {{ caption = "Defaults"; }}
            group(Numbering) {{ caption = "Numbering"; }}
        }}
    }}
}}

table {p}Item {{
    caption = "{p} Item";

    code: String(20) {{
        caption = "Code";
        notNull = true;
    }};
    description: String(100) {{
        caption = "Description";
    }};
    amount: Decimal {{
        caption = "Amount";
    }};

    primaryKey(code);
}}

page {p}ItemCard for {p}Item {{
    pageType = Card;
    caption = "{p} Item Card";

    layout {{
        area(Content) {{
            group(General) {{
                caption = "General";
                field(code);
                field(description);
                field(amount);
            }}
        }}
    }}
}}

page {p}ItemList for {p}Item {{
    pageType = Worksheet;
    cardPage = {p}ItemCard;
    caption = "{p} Items";

    layout {{
        area(Content) {{
            repeater(Lines) {{
                field(code);
                field(description);
                field(amount);
            }}
        }}
    }}
}}

codeunit {p}Upgrade {{
    /// Versioned upgrade stub — implement onUpgrade when shipping 1.0 → 1.1+.
    procedure onUpgrade(fromVersion: String, toVersion: String): boolean {{
        return true;
    }}
}}

permissionset {p}User {{
    caption = "{p} User";
    permissions = {{
        {p}Setup = R;
        {p}Item = RIM;
    }};
    execute = [{p}Upgrade];
}}
"#,
        p = prefix
    )
}

fn extension_template(prefix: &str, hosts: &ExtensionHosts) -> String {
    format!(
        r#"// Scaffolded by `bosc package new --template extension --extends {table},{page}`
// Non-invasive: do not edit the host package sources (PackCop PACK002).
tableextension {p}ItemExt extends {table} {{
    extNote: String(50) {{
        caption = "Extension Note";
    }};
}}

pageextension {p}ItemCardExt extends {page} {{
    layout {{
        addAfter(description) {{
            field(extNote);
        }}
    }}
}}

codeunit {p}ExtUpgrade {{
    procedure onUpgrade(fromVersion: String, toVersion: String): boolean {{
        return true;
    }}
}}
"#,
        p = prefix,
        table = hosts.table,
        page = hosts.page,
    )
}

fn document_template(prefix: &str) -> String {
    format!(
        r#"// Scaffolded by `bosc package new` (document + posting)
table {p}Setup {{
    caption = "{p} Setup";
    tableType = Setup;
    dataPerCompany = false;
    primaryKeyCode: String(10) {{ default = "PRIMARY"; notNull = true; }};
    docSeries: String(20) {{ caption = "Document Series"; default = "{p}-DOC"; }};
    primaryKey(primaryKeyCode);
}}

page {p}SetupCard for {p}Setup {{
    pageType = Card;
    caption = "{p} Setup";
    insertAllowed = false;
    deleteAllowed = false;
    layout {{
        area(Content) {{
            group(General) {{ field(docSeries); }}
            group(Policies) {{}}
            group(Defaults) {{}}
            group(Numbering) {{}}
        }}
    }}
}}

enum {p}DocStatus {{ Open; Posted; }}

table {p}Header {{
    caption = "{p} Header";
    tableType = Document;
    no: String(20) {{ caption = "No."; notNull = true; }};
    status: Enum({p}DocStatus) {{ caption = "Status"; }};
    amount: Decimal {{ caption = "Amount"; }};
    primaryKey(no);
}}

table {p}Line {{
    caption = "{p} Line";
    docNo: String(20) {{ caption = "Document No."; notNull = true; }};
    lineNo: Integer {{ caption = "Line No."; notNull = true; }};
    description: String(100) {{ caption = "Description"; }};
    amount: Decimal {{ caption = "Amount"; }};
    primaryKey(docNo, lineNo);
}}

page {p}Document for {p}Header {{
    pageType = Document;
    caption = "{p} Document";
    layout {{
        area(Content) {{
            group(General) {{
                field(no);
                field(status);
                field(amount);
            }}
        }}
    }}
    actions {{
        area(Processing) {{
            action(Post) {{
                caption = "Post";
                primary = true;
                onAction(rec, ctx) {{
                    const ok = ctx.call("{p}Post", "post", {{ no: rec.no }});
                    return ok;
                }}
            }}
        }}
    }}
}}

codeunit {p}Post {{
    procedure post(no: String): boolean {{
        const row = {p}Header.get(no);
        if (!row) {{
            ctx.assert(false, "Document not found");
        }}
        row.status = "Posted";
        {p}Header.modify(row);
        return true;
    }}
}}

codeunit {p}Upgrade {{
    procedure onUpgrade(fromVersion: String, toVersion: String): boolean {{
        return true;
    }}
}}

permissionset {p}User {{
    caption = "{p} User";
    permissions = {{
        {p}Setup = R;
        {p}Header = RIM;
        {p}Line = RIM;
    }};
    execute = [{p}Post, {p}Upgrade];
}}
"#,
        p = prefix
    )
}

fn factbox_template(prefix: &str) -> String {
    format!(
        r#"// Scaffolded by `bosc package new` (list + card + FactBox)
table {p}Setup {{
    caption = "{p} Setup";
    tableType = Setup;
    dataPerCompany = false;
    primaryKeyCode: String(10) {{ default = "PRIMARY"; notNull = true; }};
    primaryKey(primaryKeyCode);
}}

page {p}SetupCard for {p}Setup {{
    pageType = Card;
    caption = "{p} Setup";
    insertAllowed = false;
    deleteAllowed = false;
    layout {{
        area(Content) {{
            group(General) {{}}
            group(Policies) {{}}
            group(Defaults) {{}}
            group(Numbering) {{}}
        }}
    }}
}}

table {p}Customer {{
    caption = "{p} Customer";
    no: String(20) {{ caption = "No."; notNull = true; }};
    name: String(100) {{ caption = "Name"; }};
    balance: Decimal {{ caption = "Balance"; }};
    primaryKey(no);
}}

page {p}CustomerCard for {p}Customer {{
    pageType = Card;
    caption = "{p} Customer Card";
    layout {{
        area(Content) {{
            group(General) {{
                field(no);
                field(name);
                field(balance);
            }}
        }}
        area(FactBoxes) {{
            part({p}Stats; {p}CustomerFactBox) {{}}
        }}
    }}
}}

page {p}CustomerList for {p}Customer {{
    pageType = Worksheet;
    cardPage = {p}CustomerCard;
    caption = "{p} Customers";
    layout {{
        area(Content) {{
            repeater(Lines) {{
                field(no);
                field(name);
                field(balance);
            }}
        }}
    }}
}}

page {p}CustomerFactBox for {p}Customer {{
    pageType = ListPart;
    caption = "{p} Stats";
    layout {{
        area(Content) {{
            group(Totals) {{
                field(balance);
            }}
        }}
    }}
}}

permissionset {p}User {{
    caption = "{p} User";
    permissions = {{
        {p}Setup = R;
        {p}Customer = RIM;
    }};
}}
"#,
        p = prefix
    )
}

fn wizard_template(prefix: &str) -> String {
    format!(
        r#"// Scaffolded by `bosc package new` (setup wizard)
table {p}Setup {{
    caption = "{p} Setup";
    tableType = Setup;
    dataPerCompany = false;
    primaryKeyCode: String(10) {{ default = "PRIMARY"; notNull = true; }};
    companyName: String(100) {{ caption = "Company Name"; }};
    enabled: Boolean {{ caption = "Enabled"; default = true; }};
    primaryKey(primaryKeyCode);
}}

page {p}SetupCard for {p}Setup {{
    pageType = Card;
    caption = "{p} Setup";
    insertAllowed = false;
    deleteAllowed = false;
    layout {{
        area(Content) {{
            group(General) {{ field(companyName); field(enabled); }}
            group(Policies) {{}}
            group(Defaults) {{}}
            group(Numbering) {{}}
        }}
    }}
}}

page {p}SetupWizard for {p}Setup {{
    pageType = NavigatePage;
    caption = "{p} Setup Wizard";
    showFooter = true;
    layout {{
        area(Content) {{
            group(Step1) {{
                caption = "Welcome";
                field(companyName);
                field(enabled);
            }}
        }}
    }}
    actions {{
        action(Finish) {{
            caption = "Finish";
            primary = true;
            inFooterBar = true;
            onAction(rec, ctx) {{
                return true;
            }}
        }}
    }}
}}

permissionset {p}User {{
    caption = "{p} User";
    permissions = {{ {p}Setup = RIM; }};
}}
"#,
        p = prefix
    )
}

fn report_template(prefix: &str) -> String {
    format!(
        r#"// Scaffolded by `bosc package new` (report sample)
table {p}Setup {{
    caption = "{p} Setup";
    tableType = Setup;
    dataPerCompany = false;
    primaryKeyCode: String(10) {{ default = "PRIMARY"; notNull = true; }};
    primaryKey(primaryKeyCode);
}}

page {p}SetupCard for {p}Setup {{
    pageType = Card;
    caption = "{p} Setup";
    insertAllowed = false;
    deleteAllowed = false;
    layout {{
        area(Content) {{
            group(General) {{}}
            group(Policies) {{}}
            group(Defaults) {{}}
            group(Numbering) {{}}
        }}
    }}
}}

table {p}Row {{
    caption = "{p} Row";
    code: String(20) {{ caption = "Code"; notNull = true; }};
    label: String(100) {{ caption = "Label"; }};
    amount: Decimal {{ caption = "Amount"; }};
    primaryKey(code);
}}

report {p}Report {{
    caption = "{p} Report";
    dataset: {p}Row;
}}

permissionset {p}User {{
    caption = "{p} User";
    permissions = {{
        {p}Setup = R;
        {p}Row = R;
    }};
    execute = [{p}Report];
}}
"#,
        p = prefix
    )
}
