use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use anyhow::Result;
use bosc_syntax::{Item, Lexer, Parser, ParserError, Span, TokenKind};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

#[derive(Debug, Clone)]
struct CachedField {
    name: String,
    field_type: String,
    span: Span,
}

#[derive(Debug, Clone)]
struct CachedMethod {
    name: String,
    param_names: Vec<String>,
    span: Span,
}

#[derive(Debug, Clone)]
struct CachedSymbol {
    name: String,
    lsp_kind: u64,
    category: &'static str,
    detail: &'static str,
    doc: Option<String>,
    span: Span,
    fields: Vec<CachedField>,
    methods: Vec<CachedMethod>,
    enum_members: Vec<(String, Span)>,
}

#[derive(Debug, Clone)]
struct CachedDocument {
    text: String,
    line_starts: Vec<usize>,
    symbols: Vec<CachedSymbol>,
    program: bosc_syntax::Program,
    catalog_model: bosc_ir::ModelIR,
}

#[derive(Debug, Default)]
struct WorkspaceState {
    open_docs: HashMap<String, CachedDocument>,
    workspace_docs: HashMap<String, CachedDocument>,
    root_path: Option<PathBuf>,
    last_diags: HashMap<String, Vec<Value>>,
}

impl WorkspaceState {
    #[cfg(test)]
    fn insert_open(&mut self, uri: impl Into<String>, text: impl Into<String>) {
        let uri = uri.into();
        let (doc, _, _) = CachedDocument::parse_with_diagnostics(text.into());
        self.open_docs.insert(uri, doc);
    }

    fn get_doc(&self, uri: &str) -> Option<&CachedDocument> {
        self.open_docs
            .get(uri)
            .or_else(|| self.workspace_docs.get(uri))
    }

    fn iter_docs<'a>(&'a self, preferred_uri: Option<&'a str>) -> Vec<(&'a str, &'a CachedDocument)> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        if let Some(pref) = preferred_uri {
            if let Some(doc) = self.get_doc(pref) {
                seen.insert(pref);
                out.push((pref, doc));
            }
        }
        for (u, d) in &self.open_docs {
            if seen.insert(u.as_str()) {
                out.push((u.as_str(), d));
            }
        }
        for (u, d) in &self.workspace_docs {
            if !self.open_docs.contains_key(u.as_str()) && seen.insert(u.as_str()) {
                out.push((u.as_str(), d));
            }
        }
        out
    }
}

fn compute_line_starts(text: &str) -> Vec<usize> {
    let mut starts = vec![0];
    for (idx, b) in text.as_bytes().iter().enumerate() {
        if *b == b'\n' {
            starts.push(idx + 1);
        }
    }
    starts
}

fn utf16_col_to_char_idx(line: &str, utf16_col: usize) -> usize {
    let mut acc = 0usize;
    for (char_idx, ch) in line.chars().enumerate() {
        if acc >= utf16_col {
            return char_idx;
        }
        acc += ch.len_utf16();
    }
    line.chars().count()
}

fn char_col_to_utf16_offset(line: &str, one_based_char_col: usize) -> usize {
    let target_chars = one_based_char_col.saturating_sub(1);
    line.chars().take(target_chars).map(char::len_utf16).sum()
}

impl CachedDocument {
    fn line_str(&self, zero_line: usize) -> Option<&str> {
        let start = *self.line_starts.get(zero_line)?;
        let end = self
            .line_starts
            .get(zero_line + 1)
            .copied()
            .unwrap_or(self.text.len());
        let slice = self.text.get(start..end)?;
        Some(slice.strip_suffix('\n').unwrap_or(slice).strip_suffix('\r').unwrap_or(slice))
    }

    fn char_col_to_utf16(&self, one_based_line: usize, one_based_char_col: usize) -> usize {
        if let Some(ln) = self.line_str(one_based_line.saturating_sub(1)) {
            char_col_to_utf16_offset(ln, one_based_char_col)
        } else {
            one_based_char_col.saturating_sub(1)
        }
    }

    fn slice_up_to_utf16_position(&self, zero_line: usize, utf16_character: usize) -> String {
        let Some(line_start) = self.line_starts.get(zero_line).copied() else {
            return self.text.clone();
        };
        let prefix_lines = &self.text[..line_start];
        let mut out = String::with_capacity(line_start + utf16_character + 4);
        out.push_str(prefix_lines);
        if let Some(ln) = self.line_str(zero_line) {
            let char_idx = utf16_col_to_char_idx(ln, utf16_character);
            let byte_end = ln
                .char_indices()
                .nth(char_idx)
                .map(|(i, _)| i)
                .unwrap_or(ln.len());
            out.push_str(&ln[..byte_end]);
        }
        out
    }

    fn parse_with_diagnostics(
        text: String,
    ) -> (
        Self,
        Vec<bosc_syntax::LexerError>,
        Vec<ParserError>,
    ) {
        let line_starts = compute_line_starts(&text);
        let (tokens, lex_errors) = Lexer::new(&text).tokenize_for_parser_lossy();
        let mut parser = Parser::with_source(tokens, text.clone());
        let (program, parse_errors) = parser.parse_program_recovering();
        let symbols = extract_program_symbols(&program);
        let catalog_model = bosc_analyzer::SemanticAnalyzer::new("lsp").lower_recovering(&program);
        (
            Self {
                text,
                line_starts,
                symbols,
                program,
                catalog_model,
            },
            lex_errors,
            parse_errors,
        )
    }

    fn utf16_pos_to_byte_offset(&self, zero_line: usize, utf16_col: usize) -> Option<usize> {
        let line_start = *self.line_starts.get(zero_line)?;
        let line_str = self.line_str(zero_line)?;
        let char_idx = utf16_col_to_char_idx(line_str, utf16_col);
        let rel_bytes = line_str
            .char_indices()
            .nth(char_idx)
            .map(|(i, _)| i)
            .unwrap_or(line_str.len());
        Some(line_start + rel_bytes)
    }
}

fn extract_program_symbols(program: &bosc_syntax::Program) -> Vec<CachedSymbol> {
    let mut symbols = Vec::with_capacity(program.items.len());
    for item in &program.items {
        match item {
            Item::Table(t) => symbols.push(CachedSymbol {
                name: t.name.clone(),
                lsp_kind: 5,
                category: "table",
                detail: "Table Entity",
                doc: Some(format!("**Table `{}`**\n\nContains {} fields.", t.name, t.fields.len())),
                span: t.span.clone(),
                fields: t
                    .fields
                    .iter()
                    .map(|f| CachedField {
                        name: f.name.clone(),
                        field_type: f.field_type.to_string(),
                        span: f.span.clone(),
                    })
                    .collect(),
                methods: Vec::new(),
                enum_members: Vec::new(),
            }),
            Item::TableExtension(te) => symbols.push(CachedSymbol {
                name: te.name.clone(),
                lsp_kind: 5,
                category: "tableextension",
                detail: "Table Extension",
                doc: None,
                span: te.span.clone(),
                fields: te
                    .fields
                    .iter()
                    .map(|f| CachedField {
                        name: f.name.clone(),
                        field_type: f.field_type.to_string(),
                        span: f.span.clone(),
                    })
                    .collect(),
                methods: Vec::new(),
                enum_members: Vec::new(),
            }),
            Item::TableLogic(tl) => symbols.push(CachedSymbol {
                name: tl.target_table.clone(),
                lsp_kind: 12,
                category: "tablelogic",
                detail: "Table Logic",
                doc: None,
                span: tl.span.clone(),
                fields: Vec::new(),
                methods: Vec::new(),
                enum_members: Vec::new(),
            }),
            Item::TableLogicExtension(tle) => symbols.push(CachedSymbol {
                name: tle.name.clone(),
                lsp_kind: 12,
                category: "tablelogicextension",
                detail: "Table Logic Extension",
                doc: None,
                span: tle.span.clone(),
                fields: Vec::new(),
                methods: Vec::new(),
                enum_members: Vec::new(),
            }),
            Item::Codeunit(cu) => symbols.push(CachedSymbol {
                name: cu.name.clone(),
                lsp_kind: 12,
                category: "codeunit",
                detail: "Codeunit Domain Service",
                doc: Some(format!(
                    "**Codeunit `{}`**\n\nContains {} procedures.",
                    cu.name,
                    cu.methods.len()
                )),
                span: cu.span.clone(),
                fields: Vec::new(),
                methods: cu
                    .methods
                    .iter()
                    .map(|m| CachedMethod {
                        name: m.name.clone(),
                        param_names: m.params.iter().map(|p| p.name.clone()).collect(),
                        span: m.span.clone(),
                    })
                    .collect(),
                enum_members: Vec::new(),
            }),
            Item::Interface(i) => symbols.push(CachedSymbol {
                name: i.name.clone(),
                lsp_kind: 11,
                category: "interface",
                detail: "Interface",
                doc: None,
                span: i.span.clone(),
                fields: Vec::new(),
                methods: Vec::new(),
                enum_members: Vec::new(),
            }),
            Item::Enum(e) => symbols.push(CachedSymbol {
                name: e.name.clone(),
                lsp_kind: 10,
                category: "enum",
                detail: "Business Enum",
                doc: None,
                span: e.span.clone(),
                fields: Vec::new(),
                methods: Vec::new(),
                enum_members: e
                    .members
                    .iter()
                    .map(|m| (m.name.clone(), m.span.clone()))
                    .collect(),
            }),
            Item::EnumExtension(ee) => symbols.push(CachedSymbol {
                name: ee.name.clone(),
                lsp_kind: 10,
                category: "enumextension",
                detail: "Enum Extension",
                doc: None,
                span: ee.span.clone(),
                fields: Vec::new(),
                methods: Vec::new(),
                enum_members: Vec::new(),
            }),
            Item::StateMachine(sm) => symbols.push(CachedSymbol {
                name: sm.name.clone(),
                lsp_kind: 5,
                category: "statemachine",
                detail: "State Machine",
                doc: None,
                span: sm.span.clone(),
                fields: Vec::new(),
                methods: Vec::new(),
                enum_members: Vec::new(),
            }),
            Item::StateMachineExtension(sme) => symbols.push(CachedSymbol {
                name: sme.name.clone(),
                lsp_kind: 5,
                category: "statemachineextension",
                detail: "State Machine Extension",
                doc: None,
                span: sme.span.clone(),
                fields: Vec::new(),
                methods: Vec::new(),
                enum_members: Vec::new(),
            }),
            Item::Page(p) => symbols.push(CachedSymbol {
                name: p.name.clone(),
                lsp_kind: 7,
                category: "page",
                detail: "UI Page Layout",
                doc: None,
                span: p.span.clone(),
                fields: Vec::new(),
                methods: Vec::new(),
                enum_members: Vec::new(),
            }),
            Item::PageExtension(pe) => symbols.push(CachedSymbol {
                name: pe.name.clone(),
                lsp_kind: 7,
                category: "pageextension",
                detail: "Page Extension",
                doc: None,
                span: pe.span.clone(),
                fields: Vec::new(),
                methods: Vec::new(),
                enum_members: Vec::new(),
            }),
            Item::PermissionSet(ps) => symbols.push(CachedSymbol {
                name: ps.name.clone(),
                lsp_kind: 13,
                category: "permissionset",
                detail: "Permission Set",
                doc: None,
                span: ps.span.clone(),
                fields: Vec::new(),
                methods: Vec::new(),
                enum_members: Vec::new(),
            }),
            Item::View(v) => symbols.push(CachedSymbol {
                name: v.name.clone(),
                lsp_kind: 5,
                category: "view",
                detail: "View",
                doc: None,
                span: v.span.clone(),
                fields: Vec::new(),
                methods: Vec::new(),
                enum_members: Vec::new(),
            }),
            Item::Query(q) => symbols.push(CachedSymbol {
                name: q.name.clone(),
                lsp_kind: 5,
                category: "query",
                detail: "Query",
                doc: None,
                span: q.span.clone(),
                fields: Vec::new(),
                methods: Vec::new(),
                enum_members: Vec::new(),
            }),
            Item::Menu(m) => symbols.push(CachedSymbol {
                name: m.name.clone(),
                lsp_kind: 13,
                category: "navmenu",
                detail: "Navigation Menu",
                doc: None,
                span: m.span.clone(),
                fields: Vec::new(),
                methods: Vec::new(),
                enum_members: Vec::new(),
            }),
            Item::Report(r) => symbols.push(CachedSymbol {
                name: r.name.clone(),
                lsp_kind: 5,
                category: "report",
                detail: "Enterprise Report",
                doc: None,
                span: r.span.clone(),
                fields: Vec::new(),
                methods: Vec::new(),
                enum_members: Vec::new(),
            }),
            Item::ReportExtension(re) => symbols.push(CachedSymbol {
                name: re.name.clone(),
                lsp_kind: 5,
                category: "reportextension",
                detail: "Report Extension",
                doc: None,
                span: re.span.clone(),
                fields: Vec::new(),
                methods: Vec::new(),
                enum_members: Vec::new(),
            }),
            Item::CustomMetadata(cm) => symbols.push(CachedSymbol {
                name: cm.name.clone(),
                lsp_kind: 13,
                category: "custommetadata",
                detail: "Custom Metadata",
                doc: None,
                span: cm.span.clone(),
                fields: Vec::new(),
                methods: Vec::new(),
                enum_members: Vec::new(),
            }),
            Item::Job(j) => symbols.push(CachedSymbol {
                name: j.name.clone(),
                lsp_kind: 12,
                category: "job",
                detail: "Scheduled Job",
                doc: None,
                span: j.span.clone(),
                fields: Vec::new(),
                methods: Vec::new(),
                enum_members: Vec::new(),
            }),
            Item::WasmPlugin(wp) => symbols.push(CachedSymbol {
                name: wp.name.clone(),
                lsp_kind: 13,
                category: "wasmplugin",
                detail: "WASM Plugin",
                doc: None,
                span: wp.span.clone(),
                fields: Vec::new(),
                methods: Vec::new(),
                enum_members: Vec::new(),
            }),
        }
    }
    symbols
}

fn percent_decode_uri_path(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn uri_to_pathbuf(uri: &str) -> Option<PathBuf> {
    let stripped = uri.strip_prefix("file://")?;
    let decoded = percent_decode_uri_path(stripped);
    // Windows file:///C:/... leaves a leading '/' before the drive letter
    let trimmed = if decoded.starts_with('/')
        && decoded.as_bytes().get(2) == Some(&b':')
        && decoded.as_bytes().get(1).is_some_and(u8::is_ascii_alphabetic)
    {
        &decoded[1..]
    } else {
        decoded.as_str()
    };
    Some(PathBuf::from(trimmed))
}

fn pathbuf_to_uri(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('\\', "/");
    let encoded = raw.replace(' ', "%20");
    if encoded.starts_with('/') {
        format!("file://{encoded}")
    } else {
        format!("file:///{encoded}")
    }
}

fn index_workspace_root(root: &Path, state: &mut WorkspaceState, max_files: usize) {
    fn walk(dir: &Path, out: &mut HashMap<String, CachedDocument>, max_files: usize) {
        if out.len() >= max_files {
            return;
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            if out.len() >= max_files {
                break;
            }
            let p = entry.path();
            if p.is_dir() {
                let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
                if matches!(
                    name,
                    ".git"
                        | "node_modules"
                        | "dist"
                        | "target"
                        | "target-live"
                        | "stale-docs"
                        | "stale-docs-2"
                        | "scratch"
                        | "reports"
                        | "data"
                ) {
                    continue;
                }
                walk(&p, out, max_files);
            } else if p.extension().and_then(|e| e.to_str()) == Some("bos") {
                if let Ok(content) = std::fs::read_to_string(&p) {
                    let (doc, _, _) = CachedDocument::parse_with_diagnostics(content);
                    out.insert(pathbuf_to_uri(&p), doc);
                }
            }
        }
    }
    walk(root, &mut state.workspace_docs, max_files);
}

#[derive(Debug, Serialize, Deserialize)]
struct JsonRpcRequest {
    jsonrpc: String,
    #[serde(default)]
    id: Option<Value>,
    method: String,
    #[serde(default)]
    params: Option<Value>,
}

#[derive(Debug, Serialize, Deserialize)]
struct JsonRpcResponse {
    jsonrpc: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<Value>,
}

#[derive(Debug, Serialize, Deserialize)]
struct JsonRpcNotification {
    jsonrpc: String,
    method: String,
    params: Value,
}

pub async fn run_lsp_server() -> Result<()> {
    tracing::info!("Starting BOS Language Server (bosc lsp) on stdio...");
    let mut stdin = BufReader::new(tokio::io::stdin());
    let mut stdout = tokio::io::stdout();

    let mut state = WorkspaceState::default();

    loop {
        // Read Content-Length header
        let mut content_length: Option<usize> = None;
        loop {
            let mut line = String::new();
            let bytes_read = stdin.read_line(&mut line).await?;
            if bytes_read == 0 {
                // EOF reached
                tracing::info!("BOS LSP: stdio closed, exiting.");
                return Ok(());
            }

            let trimmed = line.trim();
            if trimmed.is_empty() {
                // Header section ends with blank line
                break;
            }

            if let Some(len_str) = trimmed.strip_prefix("Content-Length:") {
                content_length = len_str.trim().parse::<usize>().ok();
            }
        }

        let length = match content_length {
            Some(len) => len,
            None => continue,
        };

        // Read exact payload bytes
        let mut body_bytes = vec![0u8; length];
        stdin.read_exact(&mut body_bytes).await?;

        let body_str = match std::str::from_utf8(&body_bytes) {
            Ok(s) => s,
            Err(_) => continue,
        };

        let req: JsonRpcRequest = match serde_json::from_str(body_str) {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!("BOS LSP: Failed to parse JSON-RPC payload: {}", e);
                continue;
            }
        };

        match req.method.as_str() {
            "initialize" => {
                if let Some(ref params) = req.params {
                    let root_uri = params
                        .get("rootUri")
                        .and_then(|u| u.as_str())
                        .or_else(|| {
                            params
                                .get("workspaceFolders")
                                .and_then(|wf| wf.as_array())
                                .and_then(|arr| arr.first())
                                .and_then(|f| f.get("uri"))
                                .and_then(|u| u.as_str())
                        });
                    if let Some(uri) = root_uri {
                        if let Some(root_path) = uri_to_pathbuf(uri) {
                            state.root_path = Some(root_path.clone());
                            index_workspace_root(&root_path, &mut state, 256);
                        }
                    }
                }
                let res = serde_json::json!({
                    "capabilities": {
                        "textDocumentSync": {
                            "openClose": true,
                            "change": 1,
                            "save": { "includeText": true }
                        },
                        "completionProvider": {
                            "resolveProvider": false,
                            "triggerCharacters": [".", ":", "=", "@", "(", ",", ";", " ", "\"", "'"]
                        },
                        "hoverProvider": true,
                        "documentSymbolProvider": true,
                        "definitionProvider": true,
                        "referencesProvider": true,
                        "documentFormattingProvider": true,
                        "renameProvider": { "prepareProvider": true },
                        "codeActionProvider": true
                    },
                    "serverInfo": {
                        "name": "bosc-lsp",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                });
                send_response(&mut stdout, req.id, Some(res), None).await?;
            }
            "initialized" => {
                // No-op confirmation notification
            }
            "shutdown" => {
                send_response(&mut stdout, req.id, Some(Value::Null), None).await?;
            }
            "exit" => {
                break;
            }
            "textDocument/didOpen" => {
                if let Some(params) = req.params {
                    if let Some(td) = params.get("textDocument") {
                        if let (Some(uri), Some(text)) = (td.get("uri").and_then(|u| u.as_str()), td.get("text").and_then(|t| t.as_str())) {
                            validate_and_publish_diagnostics(&mut stdout, &mut state, uri, text.to_string()).await?;
                        }
                    }
                }
            }
            "textDocument/didChange" => {
                if let Some(params) = req.params {
                    if let (Some(uri), Some(changes)) = (
                        params.get("textDocument").and_then(|td| td.get("uri")).and_then(|u| u.as_str()),
                        params.get("contentChanges").and_then(|c| c.as_array()),
                    ) {
                        if let Some(last_change) = changes.last() {
                            if let Some(text) = last_change.get("text").and_then(|t| t.as_str()) {
                                validate_and_publish_diagnostics(&mut stdout, &mut state, uri, text.to_string()).await?;
                            }
                        }
                    }
                }
            }
            "textDocument/didSave" => {
                if let Some(params) = req.params {
                    if let Some(uri) = params
                        .get("textDocument")
                        .and_then(|td| td.get("uri"))
                        .and_then(|u| u.as_str())
                    {
                        let saved_text = params
                            .get("text")
                            .and_then(|t| t.as_str())
                            .map(str::to_string)
                            .or_else(|| uri_to_pathbuf(uri).and_then(|p| std::fs::read_to_string(p).ok()))
                            .or_else(|| state.get_doc(uri).map(|d| d.text.clone()));
                        if let Some(text) = saved_text {
                            let refreshed = handle_did_save(&mut state, uri, text);
                            for (target_uri, diags) in refreshed {
                                send_notification(
                                    &mut stdout,
                                    "textDocument/publishDiagnostics",
                                    serde_json::json!({
                                        "uri": target_uri,
                                        "diagnostics": diags
                                    }),
                                )
                                .await?;
                            }
                        }
                    }
                }
            }
            "workspace/didChangeWatchedFiles" => {
                if let Some(params) = req.params {
                    let refreshed = handle_watched_files(&mut state, &params);
                    for (target_uri, diags) in refreshed {
                        send_notification(
                            &mut stdout,
                            "textDocument/publishDiagnostics",
                            serde_json::json!({
                                "uri": target_uri,
                                "diagnostics": diags
                            }),
                        )
                        .await?;
                    }
                }
            }
            "textDocument/didClose" => {
                if let Some(params) = req.params {
                    if let Some(uri) = params
                        .get("textDocument")
                        .and_then(|td| td.get("uri"))
                        .and_then(|u| u.as_str())
                    {
                        state.open_docs.remove(uri);
                        state.last_diags.remove(uri);
                        send_notification(
                            &mut stdout,
                            "textDocument/publishDiagnostics",
                            serde_json::json!({
                                "uri": uri,
                                "diagnostics": []
                            }),
                        )
                        .await?;
                    }
                }
            }
            "textDocument/completion" => {
                let completions = get_completions(&req.params, &state);
                send_response(&mut stdout, req.id, Some(completions), None).await?;
            }
            "textDocument/hover" => {
                let hover = get_hover(&req.params, &state);
                send_response(&mut stdout, req.id, Some(hover), None).await?;
            }
            "textDocument/definition" => {
                let def = get_definition(&req.params, &state);
                send_response(&mut stdout, req.id, Some(def), None).await?;
            }
            "textDocument/references" => {
                let refs = get_references(&req.params, &state);
                send_response(&mut stdout, req.id, Some(refs), None).await?;
            }
            "textDocument/prepareRename" => {
                let prep = get_prepare_rename(&req.params, &state);
                send_response(&mut stdout, req.id, Some(prep), None).await?;
            }
            "textDocument/rename" => {
                let edit = get_rename(&req.params, &state);
                send_response(&mut stdout, req.id, Some(edit), None).await?;
            }
            "textDocument/formatting" => {
                let edits = get_formatting(&req.params, &state);
                send_response(&mut stdout, req.id, Some(edits), None).await?;
            }
            "textDocument/codeAction" => {
                let actions = get_code_actions(&req.params, &state);
                send_response(&mut stdout, req.id, Some(actions), None).await?;
            }
            "textDocument/documentSymbol" => {
                let symbols = get_document_symbols(&req.params, &state);
                send_response(&mut stdout, req.id, Some(symbols), None).await?;
            }
            _ => {
                if req.id.is_some() {
                    let err = serde_json::json!({
                        "code": -32601,
                        "message": format!("Method not found: {}", req.method)
                    });
                    send_response(&mut stdout, req.id, None, Some(err)).await?;
                }
            }
        }
    }

    Ok(())
}

async fn send_response(
    stdout: &mut tokio::io::Stdout,
    id: Option<Value>,
    result: Option<Value>,
    error: Option<Value>,
) -> Result<()> {
    let resp = JsonRpcResponse {
        jsonrpc: "2.0".to_string(),
        id,
        result,
        error,
    };
    let json_bytes = serde_json::to_vec(&resp)?;
    let header = format!("Content-Length: {}\r\n\r\n", json_bytes.len());
    stdout.write_all(header.as_bytes()).await?;
    stdout.write_all(&json_bytes).await?;
    stdout.flush().await?;
    Ok(())
}

async fn send_notification(
    stdout: &mut tokio::io::Stdout,
    method: &str,
    params: Value,
) -> Result<()> {
    let notif = JsonRpcNotification {
        jsonrpc: "2.0".to_string(),
        method: method.to_string(),
        params,
    };
    let json_bytes = serde_json::to_vec(&notif)?;
    let header = format!("Content-Length: {}\r\n\r\n", json_bytes.len());
    stdout.write_all(header.as_bytes()).await?;
    stdout.write_all(&json_bytes).await?;
    stdout.flush().await?;
    Ok(())
}

fn index_and_diagnose(state: &mut WorkspaceState, uri: &str, text: String) -> Vec<Value> {
    let mut diagnostics = Vec::new();
    let (doc, lex_errors, parse_errors) = CachedDocument::parse_with_diagnostics(text);

    for err in &lex_errors {
        let line = err.line();
        let zero_line = line.saturating_sub(1);
        let zero_col = doc.char_col_to_utf16(line, err.column());
        diagnostics.push(serde_json::json!({
            "range": {
                "start": { "line": zero_line, "character": zero_col },
                "end": { "line": zero_line, "character": zero_col + 1 }
            },
            "severity": 1,
            "code": bosc_ir::diag_codes::LEX_ERROR,
            "source": "bosc",
            "message": err.to_string()
        }));
    }

    for err in &parse_errors {
        if let ParserError::UnexpectedToken {
            found: TokenKind::Error(_),
            ..
        } = err
        {
            continue;
        }
        let line = err.line();
        let zero_line = line.saturating_sub(1);
        let zero_col = doc.char_col_to_utf16(line, err.column());
        diagnostics.push(serde_json::json!({
            "range": {
                "start": { "line": zero_line, "character": zero_col },
                "end": { "line": zero_line, "character": zero_col + 4 }
            },
            "severity": 1,
            "code": bosc_ir::diag_codes::PARSE_ERROR,
            "source": "bosc",
            "message": err.to_string()
        }));
    }

    if (lex_errors.is_empty() && parse_errors.is_empty()) || !doc.program.items.is_empty() {
        let sibling_models: Vec<bosc_ir::ModelIR> = state
            .iter_docs(None)
            .into_iter()
            .filter(|(other_uri, _)| *other_uri != uri)
            .map(|(_, other_doc)| other_doc.catalog_model.clone())
            .collect();
        let model = bosc_analyzer::SemanticAnalyzer::new("lsp")
            .lower_units_with_catalog(&[(Some(uri), &doc.program)], &sibling_models, false);
        for d in model.diagnostics {
            if d.file.as_deref() != Some(uri) {
                continue;
            }
            let severity = match d.severity.as_str() {
                "warning" => 2,
                "info" | "information" => 3,
                "hint" => 4,
                _ => 1,
            };
            let start_line = d.line.saturating_sub(1);
            let start_col = doc.char_col_to_utf16(d.line, d.column);
            let end_line_1 = d.end_line.max(d.line);
            let end_col_1 = d.end_column.max(d.column + 1);
            let end_line = end_line_1.saturating_sub(1);
            let end_col = doc.char_col_to_utf16(end_line_1, end_col_1);
            diagnostics.push(serde_json::json!({
                "range": {
                    "start": { "line": start_line, "character": start_col },
                    "end": { "line": end_line, "character": end_col }
                },
                "severity": severity,
                "code": d.code,
                "source": "bosc",
                "message": d.message
            }));
        }
    }

    state.last_diags.insert(uri.to_string(), diagnostics.clone());
    state.open_docs.insert(uri.to_string(), doc);
    diagnostics
}

fn handle_did_save(state: &mut WorkspaceState, uri: &str, text: String) -> Vec<(String, Vec<Value>)> {
    let mut published = Vec::new();
    let diags = index_and_diagnose(state, uri, text);
    if let Some(doc) = state.open_docs.get(uri).cloned() {
        if state.workspace_docs.contains_key(uri) {
            state.workspace_docs.insert(uri.to_string(), doc);
        }
    }
    published.push((uri.to_string(), diags));

    let sibling_open: Vec<(String, String)> = state
        .open_docs
        .iter()
        .filter(|(u, _)| u.as_str() != uri)
        .map(|(u, d)| (u.clone(), d.text.clone()))
        .collect();
    for (sib_uri, sib_text) in sibling_open {
        let sib_diags = index_and_diagnose(state, &sib_uri, sib_text);
        published.push((sib_uri, sib_diags));
    }
    published
}

fn handle_watched_files(state: &mut WorkspaceState, params: &Value) -> Vec<(String, Vec<Value>)> {
    let Some(changes) = params.get("changes").and_then(|c| c.as_array()) else {
        return Vec::new();
    };
    let mut touched_any = false;
    for ch in changes {
        let Some(uri) = ch.get("uri").and_then(|u| u.as_str()) else { continue };
        let change_type = ch.get("type").and_then(|t| t.as_u64()).unwrap_or(2);
        if uri.ends_with(".bos") {
            if change_type == 3 {
                state.workspace_docs.remove(uri);
                touched_any = true;
            } else if let Some(path) = uri_to_pathbuf(uri) {
                if let Ok(content) = std::fs::read_to_string(&path) {
                    let (doc, _, _) = CachedDocument::parse_with_diagnostics(content);
                    state.workspace_docs.insert(uri.to_string(), doc);
                    touched_any = true;
                }
            }
        } else if uri.ends_with("bos.json") || uri.ends_with("package.json") {
            if let Some(root) = state.root_path.clone() {
                state.workspace_docs.clear();
                index_workspace_root(&root, state, 256);
                touched_any = true;
            }
        }
    }

    if !touched_any {
        return Vec::new();
    }
    let open_uris: Vec<(String, String)> = state
        .open_docs
        .iter()
        .map(|(u, d)| (u.clone(), d.text.clone()))
        .collect();
    open_uris
        .into_iter()
        .map(|(u, t)| {
            let d = index_and_diagnose(state, &u, t);
            (u, d)
        })
        .collect()
}

async fn validate_and_publish_diagnostics(
    stdout: &mut tokio::io::Stdout,
    state: &mut WorkspaceState,
    uri: &str,
    text: String,
) -> Result<()> {
    let diagnostics = index_and_diagnose(state, uri, text);

    send_notification(
        stdout,
        "textDocument/publishDiagnostics",
        serde_json::json!({
            "uri": uri,
            "diagnostics": diagnostics
        }),
    )
    .await?;

    Ok(())
}

#[derive(Debug, Clone)]
struct LspScope {
    meta_kind: Option<String>,
    block_stack: Vec<String>,
    prop_assignment: Option<(String, String)>,
    after_colon_ident: Option<String>,
    page_type: Option<String>,
    in_string: bool,
}

fn strip_comments_preserving_code(prefix: &str) -> (String, bool, bool) {
    let bytes = prefix.as_bytes();
    let mut out = String::with_capacity(prefix.len());
    let mut i = 0;
    let mut in_comment = false;
    let mut in_string: Option<u8> = None;

    while i < bytes.len() {
        let ch = bytes[i];
        let next = bytes.get(i + 1).copied();
        if in_comment {
            if ch == b'*' && next == Some(b'/') {
                in_comment = false;
                i += 2;
                out.push(' ');
                continue;
            }
            i += 1;
            continue;
        }
        if let Some(q) = in_string {
            if ch == b'\\' && i + 1 < bytes.len() {
                i += 2;
                continue;
            }
            if ch == q {
                in_string = None;
                out.push('"');
            }
            i += 1;
            continue;
        }
        if ch == b'/' && next == Some(b'/') {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if ch == b'/' && next == Some(b'*') {
            in_comment = true;
            i += 2;
            continue;
        }
        if ch == b'"' || ch == b'\'' || ch == b'`' {
            in_string = Some(ch);
            out.push('"');
            i += 1;
            continue;
        }
        // Safe because we only inspect ASCII delimiters above; UTF-8 multi-byte chars are copied verbatim below
        if ch.is_ascii() {
            out.push(ch as char);
            i += 1;
        } else {
            let rest = &prefix[i..];
            if let Some(c) = rest.chars().next() {
                out.push(c);
                i += c.len_utf8();
            } else {
                i += 1;
            }
        }
    }
    (out, in_comment, in_string.is_some())
}

fn parse_header_kind(header: &str, schema: &bosc_ir::DslSchemaSpec) -> Option<(String, Option<String>)> {
    let tokens: Vec<&str> = header
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|s| !s.is_empty())
        .collect();
    if tokens.is_empty() {
        return None;
    }
    let first = tokens[0];
    // Handle `initial state Foo {`
    if first == "initial" && tokens.get(1) == Some(&"state") {
        return Some(("state".to_string(), None));
    }
    for m in &schema.meta_objects {
        if m.kind.eq_ignore_ascii_case(first) || m.aliases.iter().any(|a| a.eq_ignore_ascii_case(first)) {
            let related = tokens
                .windows(2)
                .find(|w| matches!(w[0], "for" | "extends" | "implements"))
                .map(|w| w[1].to_string());
            return Some((m.kind.clone(), related));
        }
    }
    Some((first.to_string(), None))
}

fn analyze_lsp_scope(doc: &CachedDocument, line: usize, character: usize, schema: &bosc_ir::DslSchemaSpec) -> LspScope {
    let prefix = doc.slice_up_to_utf16_position(line, character);
    let (clean, _in_comment, in_string) = strip_comments_preserving_code(&prefix);

    let mut stack: Vec<(String, bool)> = Vec::new();
    let mut meta_kind: Option<String> = None;
    let mut stmt_start = 0usize;

    for (idx, ch) in clean.char_indices() {
        match ch {
            '{' => {
                let header = clean[stmt_start..idx].trim();
                let is_top = stack.is_empty();
                let parsed = parse_header_kind(header, schema);
                if is_top {
                    if let Some((kind, _related)) = parsed {
                        meta_kind = Some(kind.clone());
                        stack.push((kind, true));
                    } else {
                        stack.push(("unknown".to_string(), true));
                    }
                } else {
                    let kind = parsed.map(|(k, _)| k).unwrap_or_else(|| "block".to_string());
                    stack.push((kind, false));
                }
                stmt_start = idx + 1;
            }
            '}' => {
                if let Some((_, is_top)) = stack.pop() {
                    if is_top {
                        meta_kind = None;
                    }
                }
                stmt_start = idx + 1;
            }
            ';' => {
                stmt_start = idx + 1;
            }
            _ => {}
        }
    }

    let mut page_type: Option<String> = None;
    if meta_kind.as_deref() == Some("page") {
        for ln in doc.text.lines() {
            let trimmed = ln.trim();
            if let Some(rest) = trimmed
                .strip_prefix("pageType")
                .or_else(|| trimmed.strip_prefix("page_type"))
            {
                let rest = rest.trim_start();
                if let Some(after_op) = rest.strip_prefix('=').or_else(|| rest.strip_prefix(':')) {
                    let val = after_op.trim().trim_end_matches(';').trim().trim_matches('"');
                    if !val.is_empty() {
                        page_type = Some(val.to_string());
                        break;
                    }
                }
            }
        }
    }

    let current_stmt = clean[stmt_start..].trim_start();
    let current_line_tail = clean.rsplit('\n').next().unwrap_or("").trim_start();

    let mut prop_assignment = None;
    let mut after_colon_ident = None;
    let check_line = if current_line_tail.contains('=') || current_line_tail.contains(':') {
        current_line_tail
    } else {
        current_stmt
    };
    if let Some(eq_idx) = check_line.rfind('=') {
        let lhs = check_line[..eq_idx].trim();
        let rhs = check_line[eq_idx + 1..].trim();
        if !lhs.is_empty() && lhs.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !rhs.contains(';') {
            prop_assignment = Some((lhs.to_string(), rhs.to_string()));
        }
    } else if let Some(col_idx) = check_line.rfind(':') {
        let lhs = check_line[..col_idx].trim();
        let rhs = check_line[col_idx + 1..].trim();
        if !lhs.is_empty() && lhs.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !rhs.contains(';') {
            prop_assignment = Some((lhs.to_string(), rhs.to_string()));
            after_colon_ident = Some(lhs.to_string());
        }
    }

    let block_stack = stack.into_iter().skip(1).map(|(k, _)| k).collect();

    LspScope {
        meta_kind,
        block_stack,
        prop_assignment,
        after_colon_ident,
        page_type,
        in_string,
    }
}

fn find_block_schema<'a>(
    meta: &'a bosc_ir::MetaObjectSchema,
    block_stack: &[String],
) -> Option<&'a bosc_ir::BlockSchema> {
    let last = block_stack.last()?;
    meta.blocks.iter().find(|b| {
        b.kind.eq_ignore_ascii_case(last) || b.aliases.iter().any(|a| a.eq_ignore_ascii_case(last))
    })
}

fn find_property_schema<'a>(
    meta: &'a bosc_ir::MetaObjectSchema,
    block_stack: &[String],
    prop_name: &str,
) -> Option<&'a bosc_ir::PropertySchema> {
    if let Some(blk) = find_block_schema(meta, block_stack) {
        if let Some(p) = blk.properties.iter().find(|p| {
            p.name.eq_ignore_ascii_case(prop_name)
                || p.aliases.iter().any(|a| a.eq_ignore_ascii_case(prop_name))
        }) {
            return Some(p);
        }
    }
    meta.properties.iter().find(|p| {
        p.name.eq_ignore_ascii_case(prop_name)
            || p.aliases.iter().any(|a| a.eq_ignore_ascii_case(prop_name))
    })
}

fn push_completion(
    items: &mut Vec<Value>,
    seen: &mut std::collections::HashSet<String>,
    label: &str,
    kind: u64,
    detail: &str,
    doc: &str,
    insert_text: &str,
) {
    if seen.insert(label.to_string()) {
        items.push(serde_json::json!({
            "label": label,
            "kind": kind,
            "detail": detail,
            "documentation": {
                "kind": "markdown",
                "value": doc
            },
            "insertText": insert_text
        }));
    }
}

fn get_completions(params: &Option<Value>, state: &WorkspaceState) -> Value {
    let schema = bosc_ir::dsl_schema_ref();
    let uri = params
        .as_ref()
        .and_then(|p| p.get("textDocument"))
        .and_then(|td| td.get("uri"))
        .and_then(|u| u.as_str());
    let line = params
        .as_ref()
        .and_then(|p| p.get("position"))
        .and_then(|pos| pos.get("line"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as usize;
    let character = params
        .as_ref()
        .and_then(|p| p.get("position"))
        .and_then(|pos| pos.get("character"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as usize;

    let scope = uri
        .and_then(|u| state.get_doc(u))
        .map(|doc| analyze_lsp_scope(doc, line, character, &schema));

    let mut items: Vec<Value> = Vec::new();
    let mut seen_labels = std::collections::HashSet::new();

    if let Some(ref sc) = scope {
        if let Some(ref mk) = sc.meta_kind {
            if let Some(meta) = schema.meta_objects.iter().find(|m| &m.kind == mk) {
                // 1. Property value completions (e.g. `pageType = `, `tableType = `, `radius = `)
                if let Some((ref prop_name, _)) = sc.prop_assignment {
                    if let Some(prop_def) = find_property_schema(meta, &sc.block_stack, prop_name) {
                        if let Some(ref enum_key) = prop_def.enum_ref {
                            if let Some(enum_opts) = schema.enums.get(enum_key) {
                                for opt in enum_opts {
                                    let insert = if prop_def.quoted && !sc.in_string {
                                        format!("\"{}\"", opt.value)
                                    } else {
                                        opt.value.clone()
                                    };
                                    push_completion(
                                        &mut items,
                                        &mut seen_labels,
                                        &opt.value,
                                        12,
                                        opt.label.as_deref().unwrap_or(&prop_def.name),
                                        opt.description.as_deref().unwrap_or(&prop_def.description),
                                        &insert,
                                    );
                                }
                            }
                        } else if prop_def.value_type == "bool" {
                            for b in ["true", "false"] {
                                push_completion(&mut items, &mut seen_labels, b, 12, "Boolean", &prop_def.description, b);
                            }
                        } else {
                            for val in &prop_def.options {
                                push_completion(&mut items, &mut seen_labels, val, 12, &prop_def.name, &prop_def.description, val);
                            }
                        }
                    } else if sc.after_colon_ident.is_some()
                        && matches!(mk.as_str(), "table" | "tableextension" | "custommetadata")
                        && sc.block_stack.is_empty()
                    {
                        for ft in &schema.field_types {
                            push_completion(&mut items, &mut seen_labels, &ft.name, 7, &ft.sql_type, &ft.description, &ft.name);
                        }
                    }
                } else {
                    // 2. Inside a declarative object or block: suggest properties, child blocks, triggers
                    let block_def = find_block_schema(meta, &sc.block_stack);
                    let props = block_def.map(|b| &b.properties).unwrap_or(&meta.properties);
                    for p in props {
                        let insert = if p.quoted {
                            format!("{} = \"\";", p.name)
                        } else {
                            format!("{} = ", p.name)
                        };
                        push_completion(
                            &mut items,
                            &mut seen_labels,
                            &p.name,
                            10, // Property
                            &p.value_type,
                            &p.description,
                            &insert,
                        );
                    }

                    if let Some(blk) = block_def {
                        let allowed_page_controls = if mk == "page"
                            && matches!(blk.kind.as_str(), "area" | "group" | "grid" | "fixed" | "flex" | "split" | "card" | "tab" | "tabs" | "container")
                        {
                            let pt = sc.page_type.as_deref().unwrap_or("Card");
                            schema.page_type_allowed_controls.get(pt)
                        } else {
                            None
                        };
                        for child_kind in &blk.child_blocks {
                            if let Some(allowed) = allowed_page_controls {
                                if !allowed.iter().any(|a| a.eq_ignore_ascii_case(child_kind)) {
                                    continue;
                                }
                            }
                            let child_blk = meta.blocks.iter().find(|b| b.kind == *child_kind);
                            push_completion(
                                &mut items,
                                &mut seen_labels,
                                child_kind,
                                14,
                                "Child Block",
                                child_blk.map(|b| b.description.as_str()).unwrap_or("Nested DSL block"),
                                child_kind,
                            );
                        }
                        for t in &blk.triggers {
                            push_completion(&mut items, &mut seen_labels, &t.name, 2, &t.signature, &t.description, &t.name);
                        }
                    } else {
                        for b in &meta.blocks {
                            if matches!(b.kind.as_str(), "layout" | "actions" | "views" | "variables" | "triggers" | "style" | "primaryKey" | "key" | "fieldgroup" | "state" | "transition" | "parameters" | "dataset" | "requestpage" | "rendering" | "permissions" | "elements" | "value" | "group" | "item" | "record" | "leftJoin") {
                                push_completion(&mut items, &mut seen_labels, &b.kind, 14, "Section / Block", &b.description, &b.kind);
                            }
                        }
                        for t in &meta.triggers {
                            push_completion(&mut items, &mut seen_labels, &t.name, 2, &t.signature, &t.description, &t.name);
                        }
                    }
                }
            }
        }
    }

    if scope.as_ref().and_then(|s| s.meta_kind.as_ref()).is_none() {
        for m in &schema.meta_objects {
            push_completion(&mut items, &mut seen_labels, &m.kind, 14, &m.label, &m.description, &m.kind);
        }
        for ft in &schema.field_types {
            push_completion(&mut items, &mut seen_labels, &ft.name, 7, &ft.sql_type, &ft.description, &ft.name);
        }
        let runtime_helpers = [
            ("calcFormula", "SIFT FlowField aggregation formula (sum, count, avg, min, max, lookup, exist).", "Directive", 14),
            ("primaryKey", "Declares primary key fields for the table.", "Directive", 14),
            ("fieldgroup", "Declares DropDown or Brick fieldgroup for lookups.", "Directive", 14),
            ("onInsert", "Pre-insert trigger before record is committed to PostgreSQL.", "Trigger", 14),
            ("onModify", "Pre-modify trigger validating changes against xRec.", "Trigger", 14),
            ("onDelete", "Pre-delete trigger enforcing referential integrity.", "Trigger", 14),
            ("require", "Finds record by PK or throws standardized NotFoundError.", "ORM Method", 2),
            ("requireActive", "Finds record by PK, throws if missing or isBlocked is true.", "ORM Method", 2),
            ("lockRequired", "Acquires SELECT FOR UPDATE lock, throws if not found.", "ORM Method", 2),
            ("ensure", "Inserts record if not existing, returns current row.", "ORM Method", 2),
            ("insertMany", "Executes bulk multi-row SQL INSERT in one roundtrip.", "ORM Method", 2),
            ("updateMany", "Updates multiple records matching filter in a single SQL operation.", "ORM Method", 2),
            ("deleteMany", "Deletes multiple records matching filter in a single SQL operation.", "ORM Method", 2),
            ("transferFields", "Copies matching fields from source record while skipping PKs and audit fields.", "Record Method", 2),
            ("cursor", "ES6 streaming generator yielding records one-by-one.", "ORM Method", 2),
            ("assert", "Asserts that a business condition is true; throws with message if falsy.", "Runtime Function", 3),
            ("advisory", "Acquires a PostgreSQL transaction-level advisory lock.", "Lock Method", 2),
            ("noseries", "Sequential number series allocation helper.", "Runtime Service", 3),
            ("today", "Returns current workDate or ISO date (YYYY-MM-DD).", "Runtime Function", 3),
            ("now", "Returns current ISO-8601 UTC timestamp.", "Runtime Function", 3),
            ("afterMinutes", "Calculates future ISO timestamp after N minutes.", "Runtime Function", 3),
            ("afterDays", "Calculates future ISO timestamp after N days.", "Runtime Function", 3),
        ];
        for (label, doc, detail, kind) in runtime_helpers {
            push_completion(&mut items, &mut seen_labels, label, kind, detail, doc, label);
        }

        // Milestone 7 developability stubs (snippet kind = 15)
        let stubs = [
            (
                "table Setup stub",
                "table ${1:Module}Setup {\n    caption = \"${1:Module} Setup\";\n    tableType = Setup;\n    primaryKeyCode: String(10) { default = \"PRIMARY\"; notNull = true; };\n    primaryKey(primaryKeyCode);\n}\n",
                "Scaffold a Setup singleton table",
            ),
            (
                "page Card stub",
                "page ${1:Name}Card for ${2:Table} {\n    pageType = Card;\n    caption = \"${1:Name}\";\n    layout {\n        area(Content) {\n            group(General) {\n                field(${3:code});\n            }\n        }\n    }\n}\n",
                "Scaffold a Card page",
            ),
            (
                "page Worksheet stub",
                "page ${1:Name}List for ${2:Table} {\n    pageType = Worksheet;\n    cardPage = ${1:Name}Card;\n    caption = \"${1:Name}s\";\n    layout {\n        area(Content) {\n            repeater(Lines) {\n                field(${3:code});\n            }\n        }\n    }\n}\n",
                "Scaffold a Worksheet (never List) page",
            ),
            (
                "tableextension stub",
                "tableextension ${1:Name}Ext extends ${2:TargetTable} {\n    ${3:extraField}: String(50) {\n        caption = \"${3:extraField}\";\n    };\n}\n",
                "Scaffold a tableextension",
            ),
        ];
        for (label, insert, doc) in stubs {
            if seen_labels.insert(label.to_string()) {
                items.push(serde_json::json!({
                    "label": label,
                    "kind": 15,
                    "detail": "BOS stub",
                    "documentation": { "kind": "markdown", "value": doc },
                    "insertText": insert,
                    "insertTextFormat": 2
                }));
            }
        }
    }

    // Semantic symbol harvesting from cached open & workspace documents (zero re-parse per request)
    for (_, doc) in state.iter_docs(uri) {
        for sym in &doc.symbols {
            match sym.category {
                "table" => {
                    if seen_labels.insert(sym.name.clone()) {
                        items.push(serde_json::json!({
                            "label": sym.name,
                            "kind": 7, // Class
                            "detail": sym.detail,
                            "documentation": sym.doc.as_ref().map(|d| serde_json::json!({
                                "kind": "markdown",
                                "value": d
                            })),
                            "insertText": sym.name
                        }));
                    }
                    for f in &sym.fields {
                        if seen_labels.insert(f.name.clone()) {
                            items.push(serde_json::json!({
                                "label": f.name,
                                "kind": 5, // Field
                                "detail": format!("Field of {}: {}", sym.name, f.field_type),
                                "insertText": f.name
                            }));
                        }
                    }
                }
                "codeunit" => {
                    if seen_labels.insert(sym.name.clone()) {
                        items.push(serde_json::json!({
                            "label": sym.name,
                            "kind": 7, // Class
                            "detail": sym.detail,
                            "documentation": sym.doc.as_ref().map(|d| serde_json::json!({
                                "kind": "markdown",
                                "value": d
                            })),
                            "insertText": sym.name
                        }));
                    }
                    for m in &sym.methods {
                        let param_names = m.param_names.join(", ");
                        let method_label = format!("{}.{}", sym.name, m.name);
                        if seen_labels.insert(m.name.clone()) {
                            items.push(serde_json::json!({
                                "label": m.name,
                                "kind": 2, // Method
                                "detail": format!("Procedure of {}", sym.name),
                                "insertText": format!("{}({})", m.name, param_names)
                            }));
                        }
                        if seen_labels.insert(method_label.clone()) {
                            items.push(serde_json::json!({
                                "label": method_label,
                                "kind": 2,
                                "detail": format!("Procedure {}.{}", sym.name, m.name),
                                "insertText": format!("{}.{}({})", sym.name, m.name, param_names)
                            }));
                        }
                    }
                }
                "enum" => {
                    if seen_labels.insert(sym.name.clone()) {
                        items.push(serde_json::json!({
                            "label": sym.name,
                            "kind": 13, // Enum
                            "detail": sym.detail,
                            "insertText": sym.name
                        }));
                    }
                    for (mem_name, _) in &sym.enum_members {
                        if seen_labels.insert(mem_name.clone()) {
                            items.push(serde_json::json!({
                                "label": mem_name,
                                "kind": 12, // Value
                                "detail": format!("Value of {}", sym.name),
                                "insertText": mem_name
                            }));
                        }
                    }
                }
                "page" | "report" => {
                    if seen_labels.insert(sym.name.clone()) {
                        items.push(serde_json::json!({
                            "label": sym.name,
                            "kind": 7,
                            "detail": sym.detail,
                            "insertText": sym.name
                        }));
                    }
                }
                _ => {}
            }
        }
    }

    serde_json::json!({
        "isIncomplete": false,
        "items": items
    })
}

fn find_symbol_span_in_doc<'a>(doc: &'a CachedDocument, word: &str) -> Option<(&'a Span, usize)> {
    for sym in &doc.symbols {
        if sym.name.eq_ignore_ascii_case(word) {
            return Some((&sym.span, sym.name.encode_utf16().count()));
        }
        for f in &sym.fields {
            if f.name.eq_ignore_ascii_case(word) {
                return Some((&f.span, f.name.encode_utf16().count()));
            }
        }
        for m in &sym.methods {
            if m.name.eq_ignore_ascii_case(word) {
                return Some((&m.span, m.name.encode_utf16().count()));
            }
        }
        for (mem_name, mem_span) in &sym.enum_members {
            if mem_name.eq_ignore_ascii_case(word) {
                return Some((mem_span, mem_name.encode_utf16().count()));
            }
        }
    }
    None
}

fn get_definition(params: &Option<Value>, state: &WorkspaceState) -> Value {
    let (target_uri, word) = match (|| {
        let p = params.as_ref()?;
        let td = p.get("textDocument")?;
        let uri = td.get("uri")?.as_str()?;
        let pos = p.get("position")?;
        let line = pos.get("line")?.as_u64()? as usize;
        let character = pos.get("character")?.as_u64()? as usize;
        let doc = state.get_doc(uri)?;
        let line_str = doc.line_str(line)?;
        let char_idx = utf16_col_to_char_idx(line_str, character);
        let word = extract_word_at_col(line_str, char_idx)?;
        Some((uri.to_string(), word))
    })() {
        Some(pair) => pair,
        None => return Value::Null,
    };

    for (doc_uri, doc) in state.iter_docs(Some(&target_uri)) {
        if let Some((span, utf16_len)) = find_symbol_span_in_doc(doc, &word) {
            let zero_line = span.line.saturating_sub(1) as usize;
            let zero_col = doc.char_col_to_utf16(span.line as usize, span.column as usize);
            return serde_json::json!({
                "uri": doc_uri,
                "range": {
                    "start": { "line": zero_line, "character": zero_col },
                    "end": { "line": zero_line, "character": zero_col + utf16_len }
                }
            });
        }
    }

    Value::Null
}

fn format_property_hover(prop: &bosc_ir::PropertySchema, schema: &bosc_ir::DslSchemaSpec) -> String {
    let mut doc = format!("**BOS Property `{}`** (`{}`)\n\n{}", prop.name, prop.value_type, prop.description);
    if let Some(ref enum_key) = prop.enum_ref {
        if let Some(vals) = schema.enums.get(enum_key) {
            let names: Vec<String> = vals.iter().map(|o| format!("`{}`", o.value)).collect();
            doc.push_str(&format!("\n\n**Valid options:** {}", names.join(", ")));
        }
    } else if prop.value_type == "bool" {
        doc.push_str("\n\n**Valid options:** `true`, `false`");
    } else if !prop.options.is_empty() {
        let names: Vec<String> = prop.options.iter().map(|o| format!("`{o}`")).collect();
        doc.push_str(&format!("\n\n**Valid options:** {}", names.join(", ")));
    }
    doc
}

fn get_hover(params: &Option<Value>, state: &WorkspaceState) -> Value {
    let (uri, line, character, word) = match (|| {
        let p = params.as_ref()?;
        let td = p.get("textDocument")?;
        let uri = td.get("uri")?.as_str()?;
        let pos = p.get("position")?;
        let line = pos.get("line")?.as_u64()? as usize;
        let character = pos.get("character")?.as_u64()? as usize;
        let doc = state.get_doc(uri)?;
        let line_str = doc.line_str(line)?;
        let char_idx = utf16_col_to_char_idx(line_str, character);
        let word = extract_word_at_col(line_str, char_idx)?;
        Some((uri, line, character, word))
    })() {
        Some(v) => v,
        None => return Value::Null,
    };

    let schema = bosc_ir::dsl_schema_ref();
    if let Some(doc) = state.get_doc(uri) {
        let scope = analyze_lsp_scope(doc, line, character, schema);
        if let Some(ref mk) = scope.meta_kind {
            if let Some(meta) = schema.meta_objects.iter().find(|m| &m.kind == mk) {
                if let Some(prop) = find_property_schema(meta, &scope.block_stack, &word) {
                    return serde_json::json!({
                        "contents": {
                            "kind": "markdown",
                            "value": format_property_hover(prop, schema)
                        }
                    });
                }
                if let Some(blk) = meta.blocks.iter().find(|b| b.kind.eq_ignore_ascii_case(&word) || b.aliases.iter().any(|a| a.eq_ignore_ascii_case(&word))) {
                    return serde_json::json!({
                        "contents": {
                            "kind": "markdown",
                            "value": format!("**BOS Block `{}`**\n\n{}", blk.kind, blk.description)
                        }
                    });
                }
            }
        }
    }

    if let Some(meta) = schema.meta_objects.iter().find(|m| m.kind == word || m.aliases.iter().any(|a| a == &word)) {
        return serde_json::json!({
            "contents": {
                "kind": "markdown",
                "value": format!("**BOS `{}` Meta-Object**\n\n{}", meta.kind, meta.description)
            }
        });
    }
    if let Some(ft) = schema.field_types.iter().find(|f| f.name == word) {
        return serde_json::json!({
            "contents": {
                "kind": "markdown",
                "value": format!("**BOS Type `{}`** (`{}`)\n\n{}", ft.name, ft.sql_type, ft.description)
            }
        });
    }
    if let Some(fx) = schema.client_expr_functions.iter().find(|f| f.name == word) {
        return serde_json::json!({
            "contents": {
                "kind": "markdown",
                "value": format!("**Page Expression `{}()`**\n\n{}", fx.name, fx.description)
            }
        });
    }

    let doc = match word.as_str() {
        "calcFormula" => "**SIFT `calcFormula` Property**\n\nDefines an aggregated FlowField computed at database read time with PostgreSQL covering index pushdown.",
        _ => return Value::Null,
    };

    serde_json::json!({
        "contents": {
            "kind": "markdown",
            "value": doc
        }
    })
}

fn extract_word_at_col(line: &str, char_idx: usize) -> Option<String> {
    extract_word_range_at_col(line, char_idx).map(|(w, _, _)| w)
}

fn extract_word_range_at_col(line: &str, char_idx: usize) -> Option<(String, usize, usize)> {
    let chars: Vec<char> = line.chars().collect();
    if char_idx >= chars.len() || (!chars[char_idx].is_alphanumeric() && chars[char_idx] != '_') {
        return None;
    }
    let mut start = char_idx;
    while start > 0 && (chars[start - 1].is_alphanumeric() || chars[start - 1] == '_') {
        start -= 1;
    }
    let mut end = char_idx;
    while end < chars.len() && (chars[end].is_alphanumeric() || chars[end] == '_') {
        end += 1;
    }
    let start_utf16: usize = chars[..start].iter().map(|c| c.len_utf16()).sum();
    let end_utf16: usize = chars[..end].iter().map(|c| c.len_utf16()).sum();
    Some((chars[start..end].iter().collect(), start_utf16, end_utf16))
}

fn is_bos_keyword(word: &str) -> bool {
    matches!(
        word,
        "table"
            | "tableextension"
            | "tablelogic"
            | "tablelogicextension"
            | "statemachine"
            | "statemachineextension"
            | "codeunit"
            | "interface"
            | "enum"
            | "enumextension"
            | "page"
            | "pageextension"
            | "report"
            | "reportextension"
            | "permissionset"
            | "view"
            | "query"
            | "navmenu"
            | "job"
            | "wasmplugin"
            | "custommetadata"
            | "layout"
            | "actions"
            | "area"
            | "group"
            | "field"
            | "action"
            | "procedure"
            | "if"
            | "else"
            | "for"
            | "return"
            | "const"
            | "let"
            | "var"
            | "true"
            | "false"
            | "null"
            | "primaryKey"
    )
}

fn is_ident_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_'
}

fn find_ident_ranges_in_doc(doc: &CachedDocument, ident: &str) -> Vec<Value> {
    if ident.is_empty() {
        return Vec::new();
    }
    let mut ranges = Vec::new();
    let mut in_block_comment = false;

    for zero_line in 0..doc.line_starts.len() {
        let Some(line) = doc.line_str(zero_line) else { continue };
        let bytes = line.as_bytes();
        let mut i = 0usize;
        let mut in_quote: Option<u8> = None;

        while i < bytes.len() {
            let b = bytes[i];
            let next = bytes.get(i + 1).copied();
            if in_block_comment {
                if b == b'*' && next == Some(b'/') {
                    in_block_comment = false;
                    i += 2;
                } else {
                    i += 1;
                }
                continue;
            }
            if let Some(q) = in_quote {
                if b == b'\\' {
                    i += 2;
                    continue;
                }
                if b == q {
                    in_quote = None;
                }
                i += 1;
                continue;
            }
            if b == b'/' && next == Some(b'/') {
                break;
            }
            if b == b'/' && next == Some(b'*') {
                in_block_comment = true;
                i += 2;
                continue;
            }
            if matches!(b, b'"' | b'\'' | b'`') {
                in_quote = Some(b);
                i += 1;
                continue;
            }
            let Some(ch) = line[i..].chars().next() else { break };
            if ch.is_ascii_alphabetic() || ch == '_' {
                let word_start = i;
                let mut word_end = i + ch.len_utf8();
                while let Some(c2) = line[word_end..].chars().next() {
                    if is_ident_char(c2) {
                        word_end += c2.len_utf8();
                    } else {
                        break;
                    }
                }
                if &line[word_start..word_end] == ident {
                    let start_utf16: usize = line[..word_start].chars().map(char::len_utf16).sum();
                    let len_utf16: usize = ident.encode_utf16().count();
                    ranges.push(serde_json::json!({
                        "start": { "line": zero_line, "character": start_utf16 },
                        "end": { "line": zero_line, "character": start_utf16 + len_utf16 }
                    }));
                }
                i = word_end;
            } else {
                i += ch.len_utf8();
            }
        }
    }
    ranges
}

fn word_at_params(params: &Option<Value>, state: &WorkspaceState) -> Option<(String, String, usize, usize, usize)> {
    let p = params.as_ref()?;
    let uri = p.get("textDocument")?.get("uri")?.as_str()?.to_string();
    let pos = p.get("position")?;
    let line = pos.get("line")?.as_u64()? as usize;
    let character = pos.get("character")?.as_u64()? as usize;
    let doc = state.get_doc(&uri)?;
    let line_str = doc.line_str(line)?;
    let char_idx = utf16_col_to_char_idx(line_str, character);
    let (word, start_utf16, end_utf16) = extract_word_range_at_col(line_str, char_idx)?;
    Some((uri, word, line, start_utf16, end_utf16))
}

fn get_references(params: &Option<Value>, state: &WorkspaceState) -> Value {
    let Some((target_uri, word, _, _, _)) = word_at_params(params, state) else {
        return serde_json::json!([]);
    };
    let include_decl = params
        .as_ref()
        .and_then(|p| p.get("context"))
        .and_then(|c| c.get("includeDeclaration"))
        .and_then(|v| v.as_bool())
        .unwrap_or(true);

    let mut decl_key: Option<(String, usize, usize)> = None;
    if !include_decl {
        for (doc_uri, doc) in state.iter_docs(Some(&target_uri)) {
            if let Some((span, _)) = find_symbol_span_in_doc(doc, &word) {
                let zline = span.line.saturating_sub(1) as usize;
                let zcol = doc.char_col_to_utf16(span.line as usize, span.column as usize);
                decl_key = Some((doc_uri.to_string(), zline, zcol));
                break;
            }
        }
    }

    let mut out = Vec::new();
    for (doc_uri, doc) in state.iter_docs(Some(&target_uri)) {
        for rng in find_ident_ranges_in_doc(doc, &word) {
            if let Some((ref d_uri, d_line, d_col)) = decl_key {
                let r_line = rng["start"]["line"].as_u64().unwrap_or(0) as usize;
                let r_col = rng["start"]["character"].as_u64().unwrap_or(0) as usize;
                if d_uri == doc_uri && d_line == r_line && d_col == r_col {
                    continue;
                }
            }
            out.push(serde_json::json!({
                "uri": doc_uri,
                "range": rng
            }));
        }
    }
    serde_json::json!(out)
}

fn get_prepare_rename(params: &Option<Value>, state: &WorkspaceState) -> Value {
    let Some((_, word, line, start_utf16, end_utf16)) = word_at_params(params, state) else {
        return Value::Null;
    };
    if is_bos_keyword(&word) || word.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        return Value::Null;
    }
    serde_json::json!({
        "range": {
            "start": { "line": line, "character": start_utf16 },
            "end": { "line": line, "character": end_utf16 }
        },
        "placeholder": word
    })
}

fn get_rename(params: &Option<Value>, state: &WorkspaceState) -> Value {
    let Some((target_uri, word, _, _, _)) = word_at_params(params, state) else {
        return Value::Null;
    };
    if is_bos_keyword(&word) {
        return Value::Null;
    }
    let Some(new_name) = params
        .as_ref()
        .and_then(|p| p.get("newName"))
        .and_then(|v| v.as_str())
    else {
        return Value::Null;
    };
    let valid_new = !new_name.is_empty()
        && new_name.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && new_name.chars().all(is_ident_char);
    if !valid_new || is_bos_keyword(new_name) {
        return Value::Null;
    }

    let mut changes = serde_json::Map::new();
    for (doc_uri, doc) in state.iter_docs(Some(&target_uri)) {
        let ranges = find_ident_ranges_in_doc(doc, &word);
        if !ranges.is_empty() {
            let edits: Vec<Value> = ranges
                .into_iter()
                .map(|rng| {
                    serde_json::json!({
                        "range": rng,
                        "newText": new_name
                    })
                })
                .collect();
            changes.insert(doc_uri.to_string(), Value::Array(edits));
        }
    }
    serde_json::json!({ "changes": Value::Object(changes) })
}

fn get_formatting(params: &Option<Value>, state: &WorkspaceState) -> Value {
    let Some(uri) = params
        .as_ref()
        .and_then(|p| p.get("textDocument"))
        .and_then(|td| td.get("uri"))
        .and_then(|u| u.as_str())
    else {
        return serde_json::json!([]);
    };
    let Some(doc) = state.get_doc(uri) else {
        return serde_json::json!([]);
    };
    let formatted = crate::script_tools::format_bos_script(&doc.text);
    if formatted == doc.text {
        return serde_json::json!([]);
    }
    let last_line = doc.line_starts.len().saturating_sub(1);
    let last_col = doc
        .line_str(last_line)
        .map(|l| l.encode_utf16().count())
        .unwrap_or(0);
    serde_json::json!([{
        "range": {
            "start": { "line": 0, "character": 0 },
            "end": { "line": last_line, "character": last_col }
        },
        "newText": formatted
    }])
}

fn levenshtein_dist(a: &str, b: &str) -> usize {
    let a_chars: Vec<char> = a.chars().collect();
    let b_chars: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b_chars.len()).collect();
    let mut curr = vec![0usize; b_chars.len() + 1];
    for (i, &ca) in a_chars.iter().enumerate() {
        curr[0] = i + 1;
        for (j, &cb) in b_chars.iter().enumerate() {
            let cost = usize::from(!ca.eq_ignore_ascii_case(&cb));
            curr[j + 1] = (prev[j + 1] + 1).min(curr[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[b_chars.len()]
}

fn wrap_mixed_decimal_expr(slice: &str) -> Option<String> {
    let ops = ["+", "-", "*", "/"];
    for op in ops {
        if let Some(pos) = slice.find(op) {
            let lhs = slice[..pos].trim();
            let rhs = slice[pos + 1..].trim();
            if lhs.is_empty() || rhs.is_empty() {
                continue;
            }
            let is_typed = |s: &str| {
                s.starts_with("rec.")
                    || s.starts_with("xRec.")
                    || s.starts_with("this.")
                    || s.starts_with("ctx.decimal(")
                    || s.chars().all(|c| c.is_ascii_digit() || c == '.')
            };
            let new_lhs = if is_typed(lhs) { lhs.to_string() } else { format!("ctx.decimal({lhs})") };
            let new_rhs = if is_typed(rhs) { rhs.to_string() } else { format!("ctx.decimal({rhs})") };
            if new_lhs != lhs || new_rhs != rhs {
                return Some(format!("{new_lhs} {op} {new_rhs}"));
            }
        }
    }
    None
}

fn get_code_actions(params: &Option<Value>, state: &WorkspaceState) -> Value {
    let Some(p) = params.as_ref() else {
        return serde_json::json!([]);
    };
    let Some(uri) = p.get("textDocument").and_then(|td| td.get("uri")).and_then(|u| u.as_str()) else {
        return serde_json::json!([]);
    };
    let Some(doc) = state.get_doc(uri) else {
        return serde_json::json!([]);
    };
    let diags: Vec<Value> = p
        .get("context")
        .and_then(|c| c.get("diagnostics"))
        .and_then(|d| d.as_array())
        .filter(|a| !a.is_empty())
        .cloned()
        .or_else(|| state.last_diags.get(uri).cloned())
        .unwrap_or_default();

    let mut actions = Vec::new();
    for diag in diags {
        let code = diag.get("code").and_then(|c| c.as_str()).unwrap_or("");
        let range = diag.get("range").cloned().unwrap_or(Value::Null);
        let msg = diag.get("message").and_then(|m| m.as_str()).unwrap_or("");

        if code == bosc_ir::diag_codes::DECIMAL_MIXED_MATH {
            if let (Some(sl), Some(sc), Some(el), Some(ec)) = (
                range["start"]["line"].as_u64(),
                range["start"]["character"].as_u64(),
                range["end"]["line"].as_u64(),
                range["end"]["character"].as_u64(),
            ) {
                if let (Some(sb), Some(eb)) = (
                    doc.utf16_pos_to_byte_offset(sl as usize, sc as usize),
                    doc.utf16_pos_to_byte_offset(el as usize, ec as usize),
                ) {
                    if sb < eb && eb <= doc.text.len() {
                        let expr_slice = &doc.text[sb..eb];
                        if let Some(fixed) = wrap_mixed_decimal_expr(expr_slice) {
                            actions.push(serde_json::json!({
                                "title": "Wrap untyped operand in ctx.decimal(...)",
                                "kind": "quickfix",
                                "diagnostics": [diag],
                                "edit": {
                                    "changes": {
                                        (uri): [{ "range": range, "newText": fixed }]
                                    }
                                }
                            }));
                        }
                    }
                }
            }
        } else if code == bosc_ir::diag_codes::MISSING_PRIMARY_KEY {
            if let Some(start_line) = range["start"]["line"].as_u64() {
                let target_line = (start_line + 1) as u32;
                if let Some(tbl) = doc.program.items.iter().find_map(|it| match it {
                    Item::Table(t) if t.span.line == target_line => Some(t),
                    _ => None,
                }) {
                    let close_byte = (tbl.span.end as usize).saturating_sub(1).min(doc.text.len());
                    let insert_line = doc.text[..close_byte].bytes().filter(|&b| b == b'\n').count();
                    let insert_pos = serde_json::json!({ "line": insert_line, "character": 0 });
                    actions.push(serde_json::json!({
                        "title": format!("Add primaryKey(id); to table '{}'", tbl.name),
                        "kind": "quickfix",
                        "diagnostics": [diag],
                        "edit": {
                            "changes": {
                                (uri): [{
                                    "range": { "start": insert_pos, "end": insert_pos },
                                    "newText": "    primaryKey(id);\n"
                                }]
                            }
                        }
                    }));
                }
            }
        } else if code == bosc_ir::diag_codes::CODEUNIT_THIS_FORBIDDEN || code == "BOS1003" {
            if let (Some(sl), Some(sc), Some(el), Some(ec)) = (
                range["start"]["line"].as_u64(),
                range["start"]["character"].as_u64(),
                range["end"]["line"].as_u64(),
                range["end"]["character"].as_u64(),
            ) {
                if let (Some(sb), Some(eb)) = (
                    doc.utf16_pos_to_byte_offset(sl as usize, sc as usize),
                    doc.utf16_pos_to_byte_offset(el as usize, ec as usize),
                ) {
                    if sb < eb && eb <= doc.text.len() {
                        let slice = &doc.text[sb..eb];
                        if let Some(rest) = slice.strip_prefix("this.") {
                            let fixed = format!(
                                "ctx.call(\"Codeunit\", \"{}\", params)",
                                rest.trim_end_matches("()")
                            );
                            actions.push(serde_json::json!({
                                "title": "Replace this.Method() with ctx.call(...)",
                                "kind": "quickfix",
                                "diagnostics": [diag],
                                "edit": {
                                    "changes": {
                                        (uri): [{ "range": range, "newText": fixed }]
                                    }
                                }
                            }));
                        }
                    }
                }
            }
        } else if code == "BOS3015" || msg.contains("pageType = List") {
            if let Some(sl) = range["start"]["line"].as_u64() {
                if let Some(line_str) = doc.line_str(sl as usize) {
                    if let Some(byte_col) = line_str.find("List") {
                        let start_utf16 = line_str[..byte_col].chars().map(char::len_utf16).sum::<usize>();
                        let end_utf16 = start_utf16 + "List".encode_utf16().count();
                        actions.push(serde_json::json!({
                            "title": "Change pageType List → Worksheet",
                            "kind": "quickfix",
                            "diagnostics": [diag],
                            "edit": {
                                "changes": {
                                    (uri): [{
                                        "range": {
                                            "start": { "line": sl, "character": start_utf16 },
                                            "end": { "line": sl, "character": end_utf16 }
                                        },
                                        "newText": "Worksheet"
                                    }]
                                }
                            }
                        }));
                    }
                }
            }
        } else if matches!(
            code,
            "BOS2003" | "BOS2004" | "BOS2008" | "BOS2026" | "BOS2027" | "BOS3002" | "BOS3502" | "BOS4003"
        ) {
            // Extract unknown column name between single quotes in diagnostic message: 'name'
            if let Some(after_q) = msg.split('\'').nth(1) {
                let bad_col = after_q;
                let mut candidates: Vec<String> = Vec::new();
                for (_, d) in state.iter_docs(Some(uri)) {
                    for tbl in &d.catalog_model.tables {
                        for c in &tbl.columns {
                            candidates.push(c.name.clone());
                        }
                    }
                }
                let best = candidates
                    .into_iter()
                    .map(|c| (levenshtein_dist(bad_col, &c), c))
                    .filter(|(dist, _)| *dist <= 3)
                    .min_by_key(|(dist, _)| *dist);
                if let Some((_, suggestion)) = best {
                    if let Some(sl) = range["start"]["line"].as_u64() {
                        if let Some(line_str) = doc.line_str(sl as usize) {
                            if let Some(byte_col) = line_str.find(bad_col) {
                                let start_utf16 = line_str[..byte_col].chars().map(char::len_utf16).sum::<usize>();
                                let end_utf16 = start_utf16 + bad_col.encode_utf16().count();
                                actions.push(serde_json::json!({
                                    "title": format!("Replace '{}' with '{}'", bad_col, suggestion),
                                    "kind": "quickfix",
                                    "diagnostics": [diag],
                                    "edit": {
                                        "changes": {
                                            (uri): [{
                                                "range": {
                                                    "start": { "line": sl, "character": start_utf16 },
                                                    "end": { "line": sl, "character": end_utf16 }
                                                },
                                                "newText": suggestion
                                            }]
                                        }
                                    }
                                }));
                            }
                        }
                    }
                }
            }
        }
    }
    serde_json::json!(actions)
}

fn get_document_symbols(params: &Option<Value>, state: &WorkspaceState) -> Value {
    let uri = match params
        .as_ref()
        .and_then(|p| p.get("textDocument"))
        .and_then(|td| td.get("uri"))
        .and_then(|u| u.as_str())
    {
        Some(u) => u,
        None => return serde_json::json!([]),
    };

    let Some(doc) = state.get_doc(uri) else {
        return serde_json::json!([]);
    };

    let mut symbols = Vec::with_capacity(doc.symbols.len());
    for sym in &doc.symbols {
        let zero_line = sym.span.line.saturating_sub(1) as usize;
        let zero_col = doc.char_col_to_utf16(sym.span.line as usize, sym.span.column as usize);
        let utf16_len = sym.name.encode_utf16().count();

        symbols.push(serde_json::json!({
            "name": sym.name,
            "kind": sym.lsp_kind,
            "range": {
                "start": { "line": zero_line, "character": zero_col },
                "end": { "line": zero_line, "character": zero_col + utf16_len }
            },
            "selectionRange": {
                "start": { "line": zero_line, "character": zero_col },
                "end": { "line": zero_line, "character": zero_col + utf16_len }
            }
        }));
    }

    serde_json::json!(symbols)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_lsp_definition_resolution() {
        let uri = "file:///test/models.bos";
        let script = r#"
table Customer {
    id: Id;
    name: Name;
    creditLimit: Money;
}

codeunit CustomerManagement {
    procedure PostCustomer(id: Id) {
        let c = Customer.get(id);
    }
}
        "#;
        let mut state = WorkspaceState::default();
        state.insert_open(uri, script);

        // Test go-to-definition for Table 'Customer'
        let params = serde_json::json!({
            "textDocument": { "uri": uri },
            "position": { "line": 9, "character": 18 } // Position over "Customer" in Customer.get(id)
        });
        let res = get_definition(&Some(params), &state);
        assert_ne!(res, Value::Null, "Customer definition must resolve");
        assert_eq!(res.get("uri").and_then(|u| u.as_str()), Some(uri));
        let start_line = res.get("range").and_then(|r| r.get("start")).and_then(|s| s.get("line")).and_then(|l| l.as_u64());
        assert_eq!(start_line, Some(1), "Customer table starts at line 1 (0-indexed)");

        // Test go-to-definition for procedure PostCustomer
        let params_proc = serde_json::json!({
            "textDocument": { "uri": uri },
            "position": { "line": 8, "character": 16 } // Position over "PostCustomer"
        });
        let res_proc = get_definition(&Some(params_proc), &state);
        assert_ne!(res_proc, Value::Null, "PostCustomer procedure must resolve");
    }

    #[test]
    fn test_lsp_semantic_completions() {
        let uri = "file:///test/schema.bos";
        let script = r#"
table Vendor {
    vendorNo: Code(20)!*;
    vendorName: Name!;
}

codeunit VendorService {
    procedure BlockVendor(vendorNo: Code) {
    }
}
        "#;
        let mut state = WorkspaceState::default();
        state.insert_open(uri, script);

        let params = serde_json::json!({
            "textDocument": { "uri": uri },
            "position": { "line": 0, "character": 0 }
        });

        let completions = get_completions(&Some(params), &state);
        let items = completions.get("items").and_then(|i| i.as_array()).expect("items array");

        let labels: Vec<&str> = items.iter().filter_map(|i| i.get("label").and_then(|l| l.as_str())).collect();
        assert!(labels.contains(&"Vendor"), "Must contain parsed table 'Vendor'");
        assert!(labels.contains(&"vendorNo"), "Must contain parsed field 'vendorNo'");
        assert!(labels.contains(&"vendorName"), "Must contain parsed field 'vendorName'");
        assert!(labels.contains(&"VendorService"), "Must contain parsed codeunit 'VendorService'");
        assert!(labels.contains(&"BlockVendor"), "Must contain parsed procedure 'BlockVendor'");
        assert!(labels.contains(&"VendorService.BlockVendor"), "Must contain qualified procedure 'VendorService.BlockVendor'");
    }

    #[test]
    fn test_lsp_scope_aware_properties_and_options() {
        let uri = "file:///test/page.bos";
        let page_script = "page UserList for User {\n    pageT\n}";
        let mut state = WorkspaceState::default();
        state.insert_open(uri, page_script);

        let labels_for = |doc: &str, line: usize, character: usize| -> Vec<String> {
            let mut st = WorkspaceState::default();
            st.insert_open(uri, doc);
            let params = serde_json::json!({
                "textDocument": { "uri": uri },
                "position": { "line": line, "character": character }
            });
            let res = get_completions(&Some(params), &st);
            res["items"]
                .as_array()
                .expect("items")
                .iter()
                .filter_map(|i| i["label"].as_str().map(str::to_string))
                .collect()
        };

        let page_props = labels_for(page_script, 1, 9);
        assert!(page_props.contains(&"pageType".to_string()), "got: {page_props:?}");
        assert!(page_props.contains(&"caption".to_string()), "got: {page_props:?}");
        assert!(!page_props.contains(&"pageextension".to_string()), "must not leak top-level keywords inside page");

        let page_type_opts = labels_for("page UserList for User {\n    pageType = \n}", 1, 15);
        assert!(page_type_opts.contains(&"Worksheet".to_string()), "got: {page_type_opts:?}");
        assert!(page_type_opts.contains(&"RoleCenter".to_string()), "got: {page_type_opts:?}");
        assert!(page_type_opts.contains(&"ConfirmationDialog".to_string()), "got: {page_type_opts:?}");

        let table_type_opts = labels_for("table Foo {\n    tableType = \n}", 1, 16);
        assert!(table_type_opts.contains(&"Normal".to_string()), "got: {table_type_opts:?}");
        assert!(table_type_opts.contains(&"Setup".to_string()), "got: {table_type_opts:?}");
        assert!(!table_type_opts.contains(&"Master".to_string()), "Master is not valid TableTypeIR");

        let radius_opts = labels_for("page UserCard for User {\n    layout {\n        group(General) {\n            style {\n                radius = \n            }\n        }\n    }\n}", 4, 25);
        assert!(radius_opts.contains(&"md".to_string()), "got: {radius_opts:?}");
        assert!(radius_opts.contains(&"full".to_string()), "got: {radius_opts:?}");

        let mut hover_state = WorkspaceState::default();
        hover_state.insert_open(uri, "page UserList for User {\n    pageType = Worksheet;\n}");
        let hover_res = get_hover(
            &Some(serde_json::json!({
                "textDocument": { "uri": uri },
                "position": { "line": 1, "character": 6 }
            })),
            &hover_state,
        );
        let hover_text = hover_res["contents"]["value"].as_str().unwrap_or("");
        assert!(hover_text.contains("Worksheet"), "hover should include valid options: {hover_text}");
    }

    #[test]
    fn test_lsp_utf16_columns_multi_error_and_workspace_close() {
        let emoji_uri = "file:///test/unicode.bos";
        // Rocket emoji '🚀' takes 1 char in Rust and 2 UTF-16 code units in LSP.
        let src = "// 🚀 note\npage EmojiPage for Customer {\n    pageType = List;\n}\n";
        let mut state = WorkspaceState::default();
        let diags = index_and_diagnose(&mut state, emoji_uri, "// 🚀 note\ntable A { # }\n#".to_string());
        assert!(diags.len() >= 2, "expected multiple lossy diagnostics, got {:?}", diags);

        // Put emoji before `table` and before reference on lines 0 & 1 to verify UTF-16 character indexing
        let same_line_src = "/* 🚀 */ table EmojiCustomer { id: Id; }\n/* 🚀 */ codeunit UseIt { procedure Run() { let r = EmojiCustomer; } }\n";
        state.insert_open(emoji_uri, same_line_src);
        let syms = get_document_symbols(
            &Some(serde_json::json!({ "textDocument": { "uri": emoji_uri } })),
            &state,
        );
        let table_sym = syms
            .as_array()
            .expect("symbols array")
            .iter()
            .find(|s| s["name"].as_str() == Some("EmojiCustomer"))
            .expect("EmojiCustomer symbol");
        // "/* " (3) + rocket (2 utf-16 units) + " */ " (4) = 9 (`t.span` starts at `table`)
        assert_eq!(table_sym["range"]["start"]["character"].as_u64(), Some(9));

        // Cursor after emoji on line 1 over "EmojiCustomer" (utf-16 offset: 3 + 2 + 4 + 41 = 50)
        let def_after_emoji = get_definition(
            &Some(serde_json::json!({
                "textDocument": { "uri": emoji_uri },
                "position": { "line": 1, "character": 52 }
            })),
            &state,
        );
        assert_eq!(def_after_emoji["uri"].as_str(), Some(emoji_uri));
        assert_eq!(def_after_emoji["range"]["start"]["character"].as_u64(), Some(9));

        // Unopened workspace file still resolves definitions; didClose removes from open_docs cleanly
        let ws_uri = "file:///test/sibling.bos";
        let (ws_doc, _, _) = CachedDocument::parse_with_diagnostics(src.to_string());
        state.workspace_docs.insert(ws_uri.to_string(), ws_doc);
        let _ = index_and_diagnose(&mut state, "file:///test/caller.bos", "page Caller for Customer { caption = \"EmojiPage\"; }\n".to_string());
        assert!(state.open_docs.contains_key("file:///test/caller.bos"));
        state.open_docs.remove("file:///test/caller.bos");
        assert!(state.get_doc("file:///test/caller.bos").is_none());
        assert!(state.get_doc(ws_uri).is_some());

        let def_ws = get_definition(
            &Some(serde_json::json!({
                "textDocument": { "uri": ws_uri },
                "position": { "line": 1, "character": 7 } // over EmojiPage
            })),
            &state,
        );
        assert_eq!(def_ws["uri"].as_str(), Some(ws_uri));
    }

    #[test]
    fn lsp_index_and_diagnose_resolves_cross_file_table_fields_and_filters_to_uri() {
        let mut state = WorkspaceState::default();
        let (tbl_doc, lex_errs, parse_errs) = CachedDocument::parse_with_diagnostics(
            "table Customer {\n    id: Id;\n    email: String(100);\n    primaryKey(id);\n}\n"
                .to_string(),
        );
        assert!(lex_errs.is_empty(), "unexpected lex errors: {:?}", lex_errs);
        assert!(parse_errs.is_empty(), "unexpected parse errors: {:?}", parse_errs);
        state.workspace_docs.insert("file:///test/customer.bos".to_string(), tbl_doc);

        let diags = index_and_diagnose(
            &mut state,
            "file:///test/card.bos",
            "page CustomerCard for Customer {\n    pageType = Card;\n    layout { area(Content) { field(email) {} } }\n}\n"
                .to_string(),
        );
        assert!(
            diags.is_empty(),
            "Expected cross-file workspace table lookup to succeed cleanly, got {:?}",
            diags
        );
    }

    #[test]
    fn lsp_incremental_did_save_watched_files_and_authoring_handlers() {
        let mut state = WorkspaceState::default();
        let cust_uri = "file:///ws/customer.bos";
        let card_uri = "file:///ws/customer_card.bos";
        let cust_src = "table Customer {\n    id: Id;\n    email: String(100);\n    primaryKey(id);\n}\n";
        let card_src = "page CustomerCard for Customer {\n    pageType = Card;\n    layout { area(Content) { field(email) {} } }\n}\n";

        let _ = index_and_diagnose(&mut state, cust_uri, cust_src.to_string());
        let _ = index_and_diagnose(&mut state, card_uri, card_src.to_string());

        // Cached per-file catalog_model enables incremental O(file) didChange lookup
        assert_eq!(state.get_doc(cust_uri).unwrap().catalog_model.tables.len(), 1);

        // References & PrepareRename & Rename across workspace documents
        let refs = get_references(
            &Some(serde_json::json!({
                "textDocument": { "uri": cust_uri },
                "position": { "line": 2, "character": 5 },
                "context": { "includeDeclaration": true }
            })),
            &state,
        );
        let ref_arr = refs.as_array().expect("refs array");
        assert!(ref_arr.len() >= 2, "expected email in both files: {refs}");

        let prep = get_prepare_rename(
            &Some(serde_json::json!({
                "textDocument": { "uri": cust_uri },
                "position": { "line": 2, "character": 5 }
            })),
            &state,
        );
        assert_eq!(prep["placeholder"].as_str(), Some("email"));

        let rename = get_rename(
            &Some(serde_json::json!({
                "textDocument": { "uri": cust_uri },
                "position": { "line": 2, "character": 5 },
                "newName": "contactEmail"
            })),
            &state,
        );
        assert!(rename["changes"][cust_uri].as_array().is_some_and(|a| !a.is_empty()));
        assert!(rename["changes"][card_uri].as_array().is_some_and(|a| !a.is_empty()));

        // Formatting via script_tools formatter
        let dirty_uri = "file:///ws/dirty.bos";
        state.insert_open(dirty_uri, "table Small {\nid: Id;\n}\n");
        let fmt_edits = get_formatting(
            &Some(serde_json::json!({ "textDocument": { "uri": dirty_uri } })),
            &state,
        );
        assert!(fmt_edits[0]["newText"].as_str().unwrap_or("").contains("    id: Id;"));

        // CodeAction for BOS2002 (insert primaryKey(id);) & BOS5010 (ctx.decimal)
        let mixed_uri = "file:///ws/mixed.bos";
        let mixed_src = "table Orders {\n    id: Id;\n    amount: Decimal(18, 2);\n    onInsert() {\n        rec.amount = rec.amount + fee;\n    }\n}\n";
        let mixed_diags = index_and_diagnose(&mut state, mixed_uri, mixed_src.to_string());
        let actions = get_code_actions(
            &Some(serde_json::json!({
                "textDocument": { "uri": mixed_uri },
                "context": { "diagnostics": mixed_diags }
            })),
            &state,
        );
        let action_titles: Vec<&str> = actions
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|a| a["title"].as_str())
            .collect();
        assert!(action_titles.iter().any(|t| t.contains("primaryKey(id)")), "{action_titles:?}");
        assert!(action_titles.iter().any(|t| t.contains("ctx.decimal")), "{action_titles:?}");

        // didSave propagates updated schema to sibling open documents
        let updated_cust = "table Customer {\n    id: Id;\n    primaryKey(id);\n}\n";
        let refreshed = handle_did_save(&mut state, cust_uri, updated_cust.to_string());
        let card_refresh = refreshed.iter().find(|(u, _)| u == card_uri).expect("sibling open card refreshed");
        assert!(
            card_refresh.1.iter().any(|d| d["code"] == "BOS3002"),
            "removing email field on save should diagnose unknown page field on sibling: {:?}",
            card_refresh.1
        );

        // watchedFiles deletion cleans workspace_docs
        let deleted = handle_watched_files(
            &mut state,
            &serde_json::json!({ "changes": [{ "uri": card_uri, "type": 3 }] }),
        );
        assert!(!deleted.is_empty());
    }
}
