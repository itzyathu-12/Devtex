use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use devtex_core::{git_status, inspect_workspace, list_directory, VERSION};
use std::path::PathBuf;

#[derive(Debug, Parser)]
#[command(name = "devtex", version = VERSION, about = "DEVTEX developer workspace")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Inspect a local project directory.
    Doctor {
        #[arg(default_value = ".")]
        path: PathBuf,
    },
    /// Show a shallow, filtered project tree.
    Inspect {
        #[arg(default_value = ".")]
        path: PathBuf,
        #[arg(default_value = "")]
        directory: String,
    },
    /// Show Git working-tree status.
    Status {
        #[arg(default_value = ".")]
        path: PathBuf,
    },
}

fn main() -> Result<()> {
    match Cli::parse().command {
        Commands::Doctor { path } => {
            let workspace = inspect_workspace(&path)
                .with_context(|| format!("Could not inspect {}", path.display()))?;
            println!(
                "DEVTEX workspace: {}\nLocation: {}\nStatus: directory is accessible",
                workspace.name,
                workspace.root.display()
            );
        }
        Commands::Inspect { path, directory } => {
            let workspace = inspect_workspace(&path)
                .with_context(|| format!("Could not inspect {}", path.display()))?;
            for entry in list_directory(&workspace.root, &directory)? {
                let kind = if entry.kind == "directory" {
                    "DIR "
                } else {
                    "FILE"
                };
                println!("{kind}  {}", entry.path);
            }
        }
        Commands::Status { path } => {
            print!("{}", git_status(path)?);
        }
    }

    Ok(())
}
