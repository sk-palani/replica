use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};
use replica_core::{
    group_similar, hash_images_parallel, is_image_path, FolderRole, ScanConfig, ScanRoot, Scanner,
};
use serde::Serialize;

#[derive(Parser)]
#[command(
    name = "replica",
    about = "Find duplicate files and similar images (CLI)",
    version = replica_core::version()
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Print engine version
    Version,
    /// Scan folders for identical files and print groups as JSON
    Scan {
        /// Directories to scan
        #[arg(required = true)]
        dirs: Vec<PathBuf>,
        /// Exclude pattern (repeatable). gitignore-like: `*.tmp`, `node_modules`, `**/build`
        #[arg(long = "exclude", value_name = "PATTERN")]
        excludes: Vec<String>,
        /// Minimum file size in bytes (default 1024)
        #[arg(long, default_value_t = 1024)]
        min_size: u64,
        /// Include hidden files and directories
        #[arg(long, default_value_t = false)]
        hidden: bool,
        /// Cross into other mounted filesystems
        #[arg(long, default_value_t = false)]
        cross_filesystems: bool,
        /// Pretty-print JSON
        #[arg(long, default_value_t = false)]
        pretty: bool,
    },
    /// Scan folders for similar images (dHash) and print groups as JSON
    Similar {
        /// Directories to scan
        #[arg(required = true)]
        dirs: Vec<PathBuf>,
        /// Max Hamming distance (default 5 = Very similar)
        #[arg(long, default_value_t = 5)]
        threshold: u32,
        /// Pretty-print JSON
        #[arg(long, default_value_t = false)]
        pretty: bool,
    },
}

#[derive(Serialize)]
struct ScanJson {
    summary: replica_core::ScanSummary,
    groups: Vec<replica_core::DuplicateGroup>,
}

#[derive(Serialize)]
struct SimilarJson {
    threshold: u32,
    groups: Vec<SimilarGroupJson>,
}

#[derive(Serialize)]
struct SimilarGroupJson {
    id: u64,
    reclaimable_bytes: u64,
    members: Vec<SimilarMemberJson>,
}

#[derive(Serialize)]
struct SimilarMemberJson {
    path: PathBuf,
    width: u32,
    height: u32,
    size: u64,
    distance: u32,
    percent_alike: u32,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Commands::Version => {
            println!("replica-core {}", replica_core::version());
        }
        Commands::Scan {
            dirs,
            excludes,
            min_size,
            hidden,
            cross_filesystems,
            pretty,
        } => {
            let mut roots = Vec::new();
            for dir in dirs {
                if !dir.is_dir() {
                    bail!("{} is not a directory", dir.display());
                }
                roots.push(ScanRoot {
                    path: dir,
                    role: FolderRole::Normal,
                });
            }
            let config = ScanConfig {
                roots,
                excludes,
                min_size,
                include_hidden: hidden,
                follow_symlinks: false,
                cross_filesystems,
            };
            let (groups, summary) =
                Scanner::run_blocking(config).context("identical-files scan failed")?;
            let out = ScanJson { summary, groups };
            if pretty {
                println!("{}", serde_json::to_string_pretty(&out)?);
            } else {
                println!("{}", serde_json::to_string(&out)?);
            }
        }
        Commands::Similar {
            dirs,
            threshold,
            pretty,
        } => {
            let mut paths = Vec::new();
            for dir in &dirs {
                if !dir.is_dir() {
                    bail!("{} is not a directory", dir.display());
                }
                collect_image_paths(dir, &mut paths);
            }
            let hashed = hash_images_parallel(&paths, |_, _, _| {});
            let groups = group_similar(&hashed, threshold);
            let out = SimilarJson {
                threshold,
                groups: groups
                    .into_iter()
                    .map(|g| SimilarGroupJson {
                        id: g.id.0,
                        reclaimable_bytes: g.reclaimable_bytes,
                        members: g
                            .members
                            .into_iter()
                            .map(|m| SimilarMemberJson {
                                path: m.image.path,
                                width: m.image.width,
                                height: m.image.height,
                                size: m.image.size,
                                distance: m.distance,
                                percent_alike: m.percent_alike,
                            })
                            .collect(),
                    })
                    .collect(),
            };
            if pretty {
                println!("{}", serde_json::to_string_pretty(&out)?);
            } else {
                println!("{}", serde_json::to_string(&out)?);
            }
        }
    }
    Ok(())
}

fn collect_image_paths(root: &Path, out: &mut Vec<PathBuf>) {
    let walker = jwalk::WalkDir::new(root).skip_hidden(true);
    for entry in walker.into_iter().flatten() {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        if is_image_path(&path) {
            out.push(path);
        }
    }
}
