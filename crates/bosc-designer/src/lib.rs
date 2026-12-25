pub mod edit_guard;
pub mod page_print;
pub mod page_source;
pub mod report_source;
pub mod span_edit;

pub use edit_guard::{EditRejection, InsertTree};
pub use page_print::{print_page, print_page_extension};
pub use page_source::{
    apply_edits, changes_from_extension, outline, print_customization, CustomizationChanges,
    PageEditOp, SourceOutline,
};
pub use report_source::{apply_report_edits, parse_report_outline, ReportEditOp, ReportOutline};
pub use span_edit::{apply_non_overlapping_splices, validate_bos_source, LineIndex, SpliceEdit};
