//! L0 Criterion benches for the lighter-faster processor path.
//!
//! Run: `cargo bench -p bosc-runtime --bench procedure_hot_path`

use criterion::{black_box, criterion_group, criterion_main, Criterion};
use rust_decimal::Decimal;
use std::str::FromStr;

fn bench_decimal_mul(c: &mut Criterion) {
    let a = Decimal::from_str("1234.5678").expect("decimal a");
    let b = Decimal::from_str("0.18").expect("decimal b");
    c.bench_function("bos_decimal_mul_gst_like", |bencher| {
        bencher.iter(|| {
            let product = black_box(a) * black_box(b);
            black_box(product)
        })
    });
}

fn bench_qbc_compile(c: &mut Criterion) {
    let source = r#"
        export function __bosRunAot(method, rec) {
            rec.total = Number(rec.qty || 0) * Number(rec.price || 0);
            return rec;
        }
    "#;
    c.bench_function("quickjs_compile_js_to_bytecode", |bencher| {
        bencher.iter(|| {
            let bytes = bosc_analyzer::bytecode_compiler::BytecodeCompiler::compile_js_to_bytecode(
                black_box("bench_module"),
                black_box(source),
            )
            .expect("bytecode compile");
            black_box(bytes.len())
        })
    });
}

fn bench_select_procedure_path(c: &mut Criterion) {
    use bosc_ir::{CodeunitIR, MethodIR, PushdownStmtIR, PushdownValueIR};
    use bosc_runtime::execution_engine::select_procedure_path;

    let pushdown_method = MethodIR {
        name: "stamp".into(),
        is_pushdown: true,
        pushdown_body: vec![PushdownStmtIR::SetField {
            field: "status".into(),
            value: PushdownValueIR::Text("Posted".into()),
        }],
        ..Default::default()
    };
    let aot_method = MethodIR {
        name: "calc".into(),
        ..Default::default()
    };
    let cu = CodeunitIR {
        name: "Bench".into(),
        package_name: String::new(),
        bound_table: None,
        is_exposed: false,
        is_transactional: false,
        is_pushdown: false,
        is_wasm: false,
        wasm_bytes: None,
        execution_mode: None,
        max_fuel: None,
        methods: vec![pushdown_method.clone(), aot_method.clone()],
    };

    c.bench_function("select_procedure_path_pushdown", |bencher| {
        bencher.iter(|| {
            black_box(select_procedure_path(
                black_box(&cu),
                black_box(&pushdown_method),
                black_box(true),
            ))
        })
    });
    c.bench_function("select_procedure_path_aot", |bencher| {
        bencher.iter(|| {
            black_box(select_procedure_path(
                black_box(&cu),
                black_box(&aot_method),
                black_box(true),
            ))
        })
    });
}

criterion_group!(
    benches,
    bench_decimal_mul,
    bench_qbc_compile,
    bench_select_procedure_path
);
criterion_main!(benches);
