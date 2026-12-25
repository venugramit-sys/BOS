#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(filter) = std::str::from_utf8(data) else {
        return;
    };
    if filter.len() > 4_096 || filter.contains('\0') {
        return;
    }
    let src = format!(
        r#"
        table Customer {{
            no: String(20);
            calc: Decimal(18, 2) {{ computed = count(CustomerLedgerEntry where {{ {filter} }}); }};
            primaryKey(no);
        }}
        "#
    );
    let Ok(tokens) = bosc_syntax::Lexer::new(&src).tokenize_for_parser() else {
        return;
    };
    let Ok(program) = bosc_syntax::Parser::with_source(tokens, src.clone()).parse_program() else {
        return;
    };
    let _model = bosc_analyzer::SemanticAnalyzer::new("bos.fuzz").lower_recovering(&program);
});
