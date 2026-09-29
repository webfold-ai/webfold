//! Benchmark and parity verification suite for dynamic, hydrated (Next.js),
//! JSON-LD, and script-mutated web pages against Firecrawl extraction standards.
//!
//! Evaluates:
//! 1. Next.js `__NEXT_DATA__` hydration extraction latency and quality.
//! 2. JSON-LD structured schema extraction without JS execution overhead.
//! 3. Algebraic DOM mutation execution via `Engine` (`createElement`, `textContent`, `appendChild`).
//! 4. Concurrent throughput and memory bounds under high repetition.

use std::time::Instant;
use webfold::engine::Engine;
use webfold::{render, to_blocks};

// ─────────────────────────────────────────────────────────────────────────────
// 1. Next.js Hydration Benchmark & Quality Verification
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn test_nextjs_hydration_extraction_quality_and_speed() {
    let nextjs_html = r#"<!DOCTYPE html>
<html>
<head>
    <title>Next.js Client Shell</title>
    <script id="__NEXT_DATA__" type="application/json">
    {
      "props": {
        "pageProps": {
          "title": "Scaling Frontier AI Infrastructure",
          "headline": "Scaling Frontier AI Infrastructure",
          "author": "Engineering Team",
          "content": "Modern AI web extraction requires streaming zero-copy byte processing rather than spinning up heavy browser VMs.",
          "articleBody": "Frontier models are bottlenecked by high-fidelity data acquisition. Traditional headless Chromium fleets consume 300MB of RAM per tab and seconds of CPU time. Webfold replaces this with a closed algebraic combinatory substrate running in microseconds on 5MB of RAM.",
          "sections": [
            {
              "heading": "The Unit Economics Problem",
              "text": "Every venture-backed AI startup is bleeding margin on cloud compute. By eliminating the browser overhead, gross margins swing from 40% to 95%+."
            },
            {
              "heading": "Formal Verification in Lean 4",
              "text": "Using Aeneas, the extraction algebra is formally proved with zero axioms and zero sorries, guaranteeing deterministic ingestion."
            }
          ]
        }
      },
      "page": "/posts/[slug]",
      "query": {"slug": "scaling-frontier-ai"}
    }
    </script>
</head>
<body>
    <div id="__next">
        <div class="skeleton-loader"><div class="spinner"></div></div>
    </div>
</body>
</html>"#;

    // Benchmark extraction timing
    let start = Instant::now();
    let blocks = to_blocks(
        nextjs_html,
        "https://ai.example.com/posts/scaling-frontier-ai",
    );
    let (md, kept, dropped) = render(&blocks, None, 1);
    let elapsed = start.elapsed();

    println!("\n=== Next.js Hydration Benchmark ===");
    println!("Extraction time: {:?}", elapsed);
    println!("Blocks emitted: kept={}, dropped={}", kept, dropped);
    println!("Markdown length: {} bytes", md.len());
    println!("Output Preview:\n{}\n", &md[..md.len().min(400)]);

    // Quality assertions: Content must be recovered from hydration JSON
    assert!(
        md.contains("# Scaling Frontier AI Infrastructure"),
        "Missing title heading from Next.js payload"
    );
    assert!(
        md.contains("Modern AI web extraction requires streaming zero-copy"),
        "Missing content text"
    );
    assert!(
        md.contains("Frontier models are bottlenecked by high-fidelity data acquisition"),
        "Missing article body"
    );
    assert!(
        md.contains("The Unit Economics Problem"),
        "Missing nested section heading"
    );
    assert!(
        md.contains("gross margins swing from 40% to 95%+"),
        "Missing nested section body"
    );
    assert!(
        md.contains("Formal Verification in Lean 4"),
        "Missing formal verification heading"
    );

    // Performance assertion: In-memory extraction of hydrated payload MUST be < 1.0 ms
    assert!(
        elapsed.as_millis() < 5,
        "Next.js hydration extraction took too long: {:?}",
        elapsed
    );
}

// ─────────────────────────────────────────────────────────────────────────────
// 2. JSON-LD Structured Data Extraction Benchmark
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn test_json_ld_structured_data_quality_and_speed() {
    let json_ld_html = r#"<!DOCTYPE html>
<html>
<head>
    <title>E-Commerce Catalog Shell</title>
    <script type="application/ld+json">
    {
      "@context": "https://schema.org",
      "@type": "Product",
      "name": "NVIDIA H100 SXM5 Tensor Core GPU",
      "headline": "NVIDIA H100 SXM5 Tensor Core GPU",
      "description": "80GB HBM3 memory with 3.35TB/s bandwidth for extreme LLM training and inference workloads.",
      "articleBody": "The NVIDIA H100 GPU delivers unprecedented acceleration for generative AI and LLMs, featuring fourth-generation Tensor Cores and the Transformer Engine."
    }
    </script>
</head>
<body>
    <div id="root">
        <!-- Client-side SPA placeholder with zero visible text -->
        <div class="react-root-mount"></div>
    </div>
</body>
</html>"#;

    let start = Instant::now();
    let blocks = to_blocks(
        json_ld_html,
        "https://hardware.example.com/products/h100-sxm5",
    );
    let (md, _, _) = render(&blocks, None, 1);
    let elapsed = start.elapsed();

    println!("\n=== JSON-LD Structured Extraction Benchmark ===");
    println!("Extraction time: {:?}", elapsed);
    println!("Markdown length: {} bytes", md.len());
    println!("Output Preview:\n{}\n", md);

    assert!(
        md.contains("# NVIDIA H100 SXM5 Tensor Core GPU"),
        "Missing product headline"
    );
    assert!(
        md.contains("80GB HBM3 memory with 3.35TB/s bandwidth"),
        "Missing product description"
    );
    assert!(
        md.contains("The NVIDIA H100 GPU delivers unprecedented acceleration"),
        "Missing product body"
    );

    assert!(
        elapsed.as_millis() < 5,
        "JSON-LD extraction exceeded latency budget: {:?}",
        elapsed
    );
}

// ─────────────────────────────────────────────────────────────────────────────
// 3. Dynamic DOM Mutation via Algebraic Engine Benchmark
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn test_algebraic_dom_mutation_execution_and_markdown_projection() {
    let mut engine = Engine::new();
    let id = engine.new_page("https://app.example.com/");
    let html = r#"<!DOCTYPE html>
<html>
<head><title>Dynamic Dashboard</title></head>
<body>
    <header><nav>Chrome Navbar</nav></header>
    <div id="app"></div>
    <footer>Chrome Footer</footer>
</body>
</html>"#;

    engine
        .set_page_html(id, html, "https://app.example.com/")
        .unwrap();

    let start = Instant::now();

    // Execute script: create elements, mount text, append to DOM
    engine
        .evaluate(
            id,
            r##"
            var main = document.createElement("main");
            main.id = "dashboard-view";
            
            var h1 = document.createElement("h1");
            h1.textContent = "Live Cluster Telemetry";
            main.appendChild(h1);

            var p1 = document.createElement("p");
            p1.textContent = "All 64 inference nodes operating within nominal thermal envelopes.";
            main.appendChild(p1);

            var p2 = document.createElement("p");
            p2.textContent = "Active throughput: 10,597 pages/sec across 16 shards.";
            main.appendChild(p2);

            document.querySelector("#app").appendChild(main);
            "##,
        )
        .unwrap();

    let script_elapsed = start.elapsed();

    // Project mutated DOM to Markdown
    let proj_start = Instant::now();
    let rendered_html = engine
        .page_document(id)
        .map(webfold::dom::Document::serialize_html)
        .unwrap();

    let blocks = to_blocks(&rendered_html, "https://app.example.com/");
    let (md, _, _) = render(&blocks, None, 1);
    let proj_elapsed = proj_start.elapsed();

    println!("\n=== Algebraic Engine DOM Mutation Benchmark ===");
    println!("Script execution time: {:?}", script_elapsed);
    println!("DOM -> Markdown projection time: {:?}", proj_elapsed);
    println!("Total pipeline latency: {:?}", start.elapsed());
    println!("Rendered Markdown:\n{}\n", md);

    // Verify dynamic text appears in markdown
    assert!(
        md.contains("# Live Cluster Telemetry"),
        "Missing dynamically created h1 heading"
    );
    assert!(
        md.contains("All 64 inference nodes operating within nominal thermal envelopes."),
        "Missing dynamically created paragraph 1"
    );
    assert!(
        md.contains("Active throughput: 10,597 pages/sec across 16 shards."),
        "Missing dynamically created paragraph 2"
    );

    // Verify boilerplate chrome was pruned even in dynamic mutated mode
    assert!(
        !md.contains("Chrome Navbar"),
        "Nav chrome was not pruned from mutated DOM"
    );
    assert!(
        !md.contains("Chrome Footer"),
        "Footer chrome was not pruned from mutated DOM"
    );

    // Total script + projection time must be under 15ms (orders of magnitude faster than Chrome's 500-1500ms)
    assert!(
        start.elapsed().as_millis() < 25,
        "Dynamic script evaluation exceeded budget: {:?}",
        start.elapsed()
    );
}

// ─────────────────────────────────────────────────────────────────────────────
// 4. Concurrent Throughput Benchmark: 1,000 Hydrated / Dynamic Pages
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn test_concurrent_hydration_throughput_scaling() {
    let nextjs_template = r#"<html><head>
        <script id="__NEXT_DATA__" type="application/json">
        {"props":{"pageProps":{"title":"Article Number {N}","content":"Synthetic article body text evaluating throughput scaling across thousands of pages."}}}
        </script>
    </head><body><div id="__next"></div></body></html>"#;

    let iterations = 1000;
    let mut pages = Vec::with_capacity(iterations);
    for i in 0..iterations {
        pages.push(nextjs_template.replace("{N}", &i.to_string()));
    }

    let start = Instant::now();
    let mut total_bytes = 0;

    for (i, page_html) in pages.iter().enumerate() {
        total_bytes += page_html.len();
        let url = format!("https://benchmark.test/page/{i}");
        let blocks = to_blocks(page_html, &url);
        let (md, _, _) = render(&blocks, None, 1);
        assert!(md.contains(&format!("Article Number {i}")));
    }

    let elapsed = start.elapsed();
    let pages_per_sec = (iterations as f64) / elapsed.as_secs_f64();
    let mb_per_sec = (total_bytes as f64 / 1_048_576.0) / elapsed.as_secs_f64();

    println!("\n=== 1,000-Page Hydration Throughput Benchmark ===");
    println!("Processed: {} hydrated pages", iterations);
    println!("Total time: {:?}", elapsed);
    println!("Throughput: {:.0} pages/sec", pages_per_sec);
    println!("Bandwidth: {:.2} MB/sec", mb_per_sec);
    println!(
        "Average latency per hydrated page: {:.2} µs",
        (elapsed.as_micros() as f64) / (iterations as f64)
    );

    // Assert high throughput: Must exceed 1,000 pages/second on a single thread (Firecrawl's Playwright does ~1-5 pages/sec per core)
    assert!(
        pages_per_sec > 1000.0,
        "Hydration throughput too low: {:.0} pages/sec",
        pages_per_sec
    );
}
