//! Report extension merging (NAV/BC `reportextension` semantics).
//!
//! Merges report extensions into a base `ReportIR`.
//! Extensions are applied in a deterministic order by extension name.

use bosc_ir::{
    ReportColumnIR, ReportDataItemIR, ReportExtensionIR, ReportIR,
};

#[derive(Debug, Clone, PartialEq)]
pub struct ReportMergeOutcome {
    pub report: ReportIR,
    pub applied_extensions: Vec<String>,
}

/// Merges a base report with all applicable report extensions.
pub fn merge_report_with_extensions(base: &ReportIR, extensions: &[ReportExtensionIR]) -> ReportIR {
    merge_report_detailed(base, extensions).report
}

pub fn merge_report_detailed(base: &ReportIR, extensions: &[ReportExtensionIR]) -> ReportMergeOutcome {
    let mut report = base.clone();
    let mut applied_extensions = Vec::new();

    // Sort extensions deterministically by name
    let mut sorted_exts: Vec<&ReportExtensionIR> = extensions
        .iter()
        .filter(|e| e.target_report.eq_ignore_ascii_case(&base.name))
        .collect();
    sorted_exts.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));

    for ext in sorted_exts {
        applied_extensions.push(ext.name.clone());

        // 1. Merge parameters
        for p in &ext.parameters {
            if !report.parameters.iter().any(|existing| existing.name.eq_ignore_ascii_case(&p.name)) {
                report.parameters.push(p.clone());
            }
        }

        // 2. Merge added data sources
        for ds in &ext.added_data_sources {
            if !report.data_sources.iter().any(|existing| existing.name.eq_ignore_ascii_case(&ds.name)) {
                report.data_sources.push(ds.clone());
            }
        }

        // 3. Merge added data items
        for di in &ext.added_data_items {
            if !report.data_items.iter().any(|existing| existing.name.eq_ignore_ascii_case(&di.name)) {
                report.data_items.push(di.clone());
            }
        }

        // 4. Merge added columns into targeted data items
        for (target_di_name, col) in &ext.added_columns {
            inject_column_recursive(&mut report.data_items, target_di_name, col);
        }

        // 5. Merge request filter fields
        for (target_di_name, fields) in &ext.request_filter_fields {
            inject_filter_fields_recursive(&mut report.data_items, target_di_name, fields);
        }

        // 6. Merge added layouts
        for layout in &ext.added_layouts {
            if !report.rendering.iter().any(|existing| existing.name.eq_ignore_ascii_case(&layout.name)) {
                if layout.is_default {
                    for l in &mut report.rendering {
                        l.is_default = false;
                    }
                    report.default_layout = Some(layout.name.clone());
                }
                report.rendering.push(layout.clone());
            }
        }

        // 7. Merge triggers
        for trg in &ext.triggers {
            report.triggers.push(trg.clone());
        }
    }

    ReportMergeOutcome {
        report,
        applied_extensions,
    }
}

fn inject_column_recursive(items: &mut [ReportDataItemIR], target_name: &str, col: &ReportColumnIR) -> bool {
    for item in items.iter_mut() {
        if item.name.eq_ignore_ascii_case(target_name) {
            if !item.columns.iter().any(|c| c.name.eq_ignore_ascii_case(&col.name)) {
                item.columns.push(col.clone());
            }
            return true;
        }
        if inject_column_recursive(&mut item.data_items, target_name, col) {
            return true;
        }
    }
    false
}

fn inject_filter_fields_recursive(items: &mut [ReportDataItemIR], target_name: &str, fields: &[String]) -> bool {
    for item in items.iter_mut() {
        if item.name.eq_ignore_ascii_case(target_name) {
            for f in fields {
                if !item.request_filter_fields.iter().any(|existing| existing.eq_ignore_ascii_case(f)) {
                    item.request_filter_fields.push(f.clone());
                }
            }
            return true;
        }
        if inject_filter_fields_recursive(&mut item.data_items, target_name, fields) {
            return true;
        }
    }
    false
}
