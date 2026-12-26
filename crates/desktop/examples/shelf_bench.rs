use audnext_desktop::Shelf;
use std::time::{Duration, Instant};

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn main() -> rusqlite::Result<()> {
    let start = Instant::now();
    let shelf = Shelf::demo(100_000)?;
    let indexed = start.elapsed();
    let page = shelf.search("", 0, 101)?;
    assert_eq!(page[100].id, 101);
    println!(
        "books=100000 index_ms={:.2} first_page_including_index_ms={:.2}",
        ms(indexed),
        ms(start.elapsed())
    );
    // Keep separate distributions for common, rare, missing and deep queries.
    for (case, query, offset, hits) in [
        ("browse", "", 99_900, 100),
        ("title", "森林", 0, 101),
        ("author", "林舟", 0, 101),
        ("single", "林", 0, 101),
        ("serial", "099987", 0, 1),
        ("missing", "无此书目", 0, 0),
        ("deep", "森林", 9_900, 100),
    ] {
        let mut samples = Vec::with_capacity(100);
        for i in 0..105 {
            let now = Instant::now();
            let page = shelf.search(query, offset, 101)?;
            let time = now.elapsed();
            assert_eq!(page.len(), hits);
            if i >= 5 {
                samples.push(time)
            }
        }
        samples.sort_unstable();
        println!(
            "case={case:7} n=100 p50_ms={:.3} p95_ms={:.3} p99_ms={:.3} max_ms={:.3}",
            ms(samples[49]),
            ms(samples[94]),
            ms(samples[98]),
            ms(samples[99])
        );
    }
    Ok(())
}
