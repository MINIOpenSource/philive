use std::path::PathBuf;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 2 {
        eprintln!("Usage: migrate_rephi <chart_cache_root> <replays_dir> [<replays_dir2> ...]");
        std::process::exit(2);
    }
    let chart_cache_root = PathBuf::from(&args[0]);
    std::fs::create_dir_all(&chart_cache_root)?;

    let mut grand_old = 0u64;
    let mut grand_new = 0u64;
    let mut grand_converted = 0usize;
    let mut grand_skipped = 0usize;
    let mut grand_extracted = 0usize;
    let mut grand_failed = 0usize;

    for dir_arg in &args[1..] {
        let dir = PathBuf::from(dir_arg);
        if !dir.is_dir() {
            eprintln!("[skip] not a directory: {}", dir.display());
            continue;
        }
        let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)?
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.extension()
                    .and_then(|s| s.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("rephi"))
            })
            .collect();
        files.sort();

        let mut dir_old = 0u64;
        let mut dir_new = 0u64;
        let mut dir_converted = 0usize;
        let mut dir_skipped = 0usize;
        let mut dir_extracted = 0usize;
        let mut dir_failed = 0usize;

        for path in files {
            match prpr::rephi::migrate_rephi_file_to_v3(&path, &chart_cache_root) {
                Ok(rep) => {
                    dir_old += rep.old_bytes;
                    dir_new += rep.new_bytes;
                    if rep.already_v3 {
                        dir_skipped += 1;
                    } else {
                        dir_converted += 1;
                    }
                    if rep.extracted_chart {
                        dir_extracted += 1;
                    }
                }
                Err(err) => {
                    dir_failed += 1;
                    eprintln!("[ERR] {}: {err:#}", path.display());
                }
            }
        }

        println!(
            "[DONE] {} -> converted={}, already_v3={}, extracted_charts={}, failed={}, size: {:.2} MB -> {:.2} MB",
            dir.display(),
            dir_converted,
            dir_skipped,
            dir_extracted,
            dir_failed,
            dir_old as f64 / (1024.0 * 1024.0),
            dir_new as f64 / (1024.0 * 1024.0),
        );

        grand_old += dir_old;
        grand_new += dir_new;
        grand_converted += dir_converted;
        grand_skipped += dir_skipped;
        grand_extracted += dir_extracted;
        grand_failed += dir_failed;
    }

    println!(
        "[TOTAL] converted={}, already_v3={}, extracted_charts={}, failed={}, size: {:.2} MB -> {:.2} MB",
        grand_converted,
        grand_skipped,
        grand_extracted,
        grand_failed,
        grand_old as f64 / (1024.0 * 1024.0),
        grand_new as f64 / (1024.0 * 1024.0),
    );
    if grand_failed > 0 {
        std::process::exit(1);
    }
    Ok(())
}
