//! Throughput of the ONE lift on a JSX surface.
//!
//! `REG-1`: the number exists so a future claim ("the lift is slow") has something to be measured
//! against. It is not a comparison against any compile-to-JS tool — none of them are in the graph.
use webfold::lift::lift_js;
use std::time::Instant;

#[test]
fn jsx_lift_throughput() {
    let unit = r#"x = <div className="card"><h2>{title}</h2><ul>{items.map((i) => <li key={i}>{i.label}</li>)}</ul><button onClick={submit}>Send</button></div>;"#;
    let n = 1000;
    for _ in 0..10 { lift_js(unit).expect("lift"); }
    let t = Instant::now();
    let mut bytes = 0usize;
    for _ in 0..n { bytes += format!("{:?}", lift_js(unit).expect("lift")).len(); }
    let el = t.elapsed();
    println!(
        "THROUGHPUT n={n} total={el:?} per_call={:.3} ms source_bytes={} term_bytes={}",
        el.as_secs_f64() * 1000.0 / n as f64, unit.len(), bytes
    );
    println!(
        "PER_MB {:.1} ms/MiB of source",
        el.as_secs_f64() * 1000.0 / (unit.len() as f64 * n as f64 / 1_048_576.0)
    );
}
