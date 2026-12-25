//! Publish gate: the only analyzer entry points a deploy, package build, or install may use.
//!
//! Unlike the recovering lowerings used by the LSP and Studio, every function here
//! - parses strictly (a single lexer or parser error refuses the publish, so a partial AST is never lowered),
//! - lowers against a closed catalog (unresolved tables, fields, pages, and codeunits are errors),
//! - returns `Err` when *any* diagnostic has severity `Error`, including script diagnostics
//!   (`BOS1004` eval, `BOS1005` raw DDL, `BOS5011` decimal text), page diagnostics (`BOS3007`, `BOS3010`)
//!   and lowering errors such as an unsupported FlowField filter.

use bosc_ir::*;
use bosc_syntax::{parse_program_strict, Program};
use thiserror::Error;

use crate::page_resolver::{compile_page, PageCatalog};
use crate::{AnalyzerError, SemanticAnalyzer};

#[derive(Debug, Error)]
pub enum PublishError {
    #[error("publish refused: {file}:{line}:{column}: syntax error: {message}")]
    Syntax { file: String, line: usize, column: usize, message: String },
    #[error("publish refused: {count} error diagnostic(s); first [{first_code}] {first_message}")]
    Diagnostics {
        count: usize,
        first_code: String,
        first_message: String,
        diagnostics: Vec<CompilerDiagnosticIR>,
    },
    #[error("publish refused: {0}")]
    Analyzer(#[from] AnalyzerError),
}

impl PublishError {
    /// Every `Error` diagnostic that blocked the publish (empty for syntax and analyzer errors).
    pub fn diagnostics(&self) -> &[CompilerDiagnosticIR] {
        match self {
            Self::Diagnostics { diagnostics, .. } => diagnostics,
            Self::Syntax { .. } | Self::Analyzer(_) => &[],
        }
    }
}

/// A compiled page was refused because its compilation produced `Error` diagnostics
/// (for example `BOS3010` unknown page type, which would otherwise be rendered as a Card).
#[derive(Debug, Error)]
#[error("page '{page}' cannot be published: {} error(s); first [{}] {}", .diagnostics.len(), .diagnostics.first().map(|d| d.code.as_str()).unwrap_or(""), .diagnostics.first().map(|d| d.message.as_str()).unwrap_or(""))]
pub struct PagePublishError {
    pub page: String,
    pub diagnostics: Vec<PageDiagnosticIR>,
}

/// Fails with [`PublishError::Diagnostics`] when `model` carries any `Error` diagnostic.
pub fn ensure_publishable(model: ModelIR) -> Result<ModelIR, PublishError> {
    let errors: Vec<CompilerDiagnosticIR> = model
        .diagnostics
        .iter()
        .filter(|d| d.severity == DiagnosticSeverity::Error)
        .cloned()
        .collect();
    match errors.first() {
        None => Ok(model),
        Some(first) => Err(PublishError::Diagnostics {
            count: errors.len(),
            first_code: first.code.clone(),
            first_message: first.message.clone(),
            diagnostics: errors,
        }),
    }
}

/// Compiles one page for publishing. Unlike [`compile_page`], any `Error` diagnostic (unknown page type,
/// missing developer-extension anchor, unknown field, ...) refuses the page instead of returning a
/// substituted page.
pub fn compile_page_for_publish(
    base: &PageIR,
    extensions: &[PageExtensionIR],
    catalog: &dyn PageCatalog,
) -> Result<CompiledPageIR, PagePublishError> {
    let result = compile_page(base, extensions, catalog);
    let errors: Vec<PageDiagnosticIR> = result
        .diagnostics
        .into_iter()
        .filter(|d| d.severity == PageDiagnosticSeverity::Error)
        .collect();
    if errors.is_empty() {
        Ok(result.page)
    } else {
        Err(PagePublishError { page: base.name.clone(), diagnostics: errors })
    }
}

impl SemanticAnalyzer {
    /// Publish-mode compile of one strictly parsed program (`Parser::parse_program`, never the
    /// recovering parser). Forces a closed catalog and fails on any `Error` diagnostic.
    pub fn compile_for_publish(&self, program: &Program) -> Result<ModelIR, PublishError> {
        self.compile_units_for_publish(&[(None, program)], &[])
    }

    /// Publish-mode compile of several strictly parsed units against their dependency models.
    pub fn compile_units_for_publish(
        &self,
        units: &[(Option<&str>, &Program)],
        dep_models: &[ModelIR],
    ) -> Result<ModelIR, PublishError> {
        let (model, first_fatal) = self.lower_units_publish(units, dep_models);
        let model = ensure_publishable(model)?;
        match first_fatal {
            Some(err) => Err(PublishError::Analyzer(err)),
            None => Ok(model),
        }
    }

    /// Publish-mode compile from source text: each `(file, source)` is lexed and parsed strictly, so any
    /// syntax error refuses the publish before lowering. This is the recommended deploy entry point.
    pub fn compile_sources_for_publish(
        &self,
        sources: &[(Option<&str>, &str)],
        dep_models: &[ModelIR],
    ) -> Result<ModelIR, PublishError> {
        let mut programs = Vec::with_capacity(sources.len());
        for (file, src) in sources {
            let program = parse_program_strict(src).map_err(|e| PublishError::Syntax {
                file: file.unwrap_or("<source>").to_string(),
                line: e.line(),
                column: e.column(),
                message: e.to_string(),
            })?;
            programs.push((*file, program));
        }
        let units: Vec<(Option<&str>, &Program)> = programs.iter().map(|(f, p)| (*f, p)).collect();
        self.compile_units_for_publish(&units, dep_models)
    }
}
