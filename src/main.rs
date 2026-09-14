//! bc-pop: pull, version, reshape, and plot BC sub-provincial population
//! estimates and projections from the BC Data Catalog.

mod api;
mod download;
mod manifest;
mod plot;
mod transform;

use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};

use plot::PlotFormat;

#[derive(Parser)]
#[command(
    name = "bc-pop",
    version,
    about = "Pull, version, reshape (wide->long), and plot the BC sub-provincial population dataset"
)]
struct Cli {
    /// Data directory (holds raw/, versions/, long/, plots/, manifest.json).
    #[arg(long, global = true, default_value = "data")]
    data_dir: PathBuf,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Download the catalogue resources and snapshot a new version when content changes.
    Pull,

    /// Melt the wide raw CSVs into long format under data_dir/long/.
    Long,

    /// Render totals and group time-series charts from the long data.
    Plot {
        /// Chart output format: png or svg.
        #[arg(long, default_value = "svg")]
        format: String,
    },

    /// pull -> long -> plot in one step.
    Pipeline {
        #[arg(long, default_value = "svg")]
        format: String,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Pull => {
            let report = download::pull(&cli.data_dir)?;
            match &report.new_version {
                Some(v) => println!(
                    "pulled {} resources (~{:.1} MB); new snapshot {} in data/versions/{}/",
                    report.resource_count,
                    report.total_bytes as f64 / 1e6,
                    v.version,
                    v.dir
                ),
                None => println!(
                    "pulled {} resources (~{:.1} MB); no content changes, no new snapshot",
                    report.resource_count,
                    report.total_bytes as f64 / 1e6
                ),
            }
            if !report.changed.is_empty() {
                println!("changed/added: {}", report.changed.join(", "));
            }
        }
        Command::Long => {
            let layout = download::Layout::new(&cli.data_dir);
            let long_dir = layout.long;
            let (n_files, n_rows) = transform_all(&layout.raw, &long_dir)?;
            println!(
                "melted {n_files} files into {} ({n_rows} long rows)",
                long_dir.display()
            );
        }
        Command::Plot { format } => {
            let plot_format = PlotFormat::parse(&format)?;
            let layout = download::Layout::new(&cli.data_dir);
            let long_dir = layout.long;
            let summary = plot::generate_all(&long_dir, &layout.plots, plot_format)?;
            println!(
                "wrote {} charts from {} long files to {}",
                summary.charts,
                summary.long_files,
                layout.plots.display()
            );
        }
        Command::Pipeline { format } => {
            let plot_format = PlotFormat::parse(&format)?;
            let layout = download::Layout::new(&cli.data_dir);
            let long_dir = layout.long;

            let report = download::pull(&cli.data_dir)?;
            match &report.new_version {
                Some(v) => println!(
                    "pulled {} resources; new snapshot {} ({})",
                    report.resource_count, v.version, v.dir
                ),
                None => println!("pulled {} resources; unchanged", report.resource_count),
            }

            let (n_files, n_rows) = transform_all(&layout.raw, &long_dir)?;
            println!("long: melted {n_files} files ({n_rows} rows)");

            let summary = plot::generate_all(&long_dir, &layout.plots, plot_format)?;
            println!(
                "plots: {} charts in {}",
                summary.charts,
                layout.plots.display()
            );
        }
    }
    Ok(())
}

fn transform_all(raw_dir: &std::path::Path, long_dir: &std::path::Path) -> Result<(usize, u64)> {
    std::fs::create_dir_all(long_dir)?;
    let mut n_files = 0usize;
    let mut n_rows = 0u64;
    for entry in
        std::fs::read_dir(raw_dir).with_context(|| format!("list {}", raw_dir.display()))?
    {
        let path = entry?.path();
        if path.extension().and_then(|e| e.to_str()) != Some("csv") {
            continue;
        }
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("data");
        let dst = long_dir.join(format!("{stem}-long.csv"));
        let count = transform::melt(&path, &dst)?;
        n_files += 1;
        n_rows += count;
    }
    Ok((n_files, n_rows))
}
