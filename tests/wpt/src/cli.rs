use crate::DEFAULT_WPT_DIR_NAME;
use crate::default_wpt_dir;
use anyhow::{anyhow, bail};
use std::env;
use std::num::NonZeroUsize;
use std::path::PathBuf;

#[derive(Debug)]
pub struct Args {
    pub mode: RunMode,
    pub ahem_font: Option<PathBuf>,
    pub browser_font: bool,
    pub wpt_dir: PathBuf,
    pub skip_download: bool,
    pub failure_images_only: bool,
    pub chrome_workers: NonZeroUsize,
}

#[derive(Debug)]
pub enum RunMode {
    AllCss { filter: Option<String> },
    Pair { test: PathBuf, reference: PathBuf },
}

impl Args {
    pub fn parse() -> anyhow::Result<Self> {
        Self::parse_from(env::args().skip(1))
    }

    fn parse_from(args: impl IntoIterator<Item = String>) -> anyhow::Result<Self> {
        let mut positional = Vec::new();
        let mut ahem_font = None;
        let mut browser_font = false;
        let mut wpt_dir = default_wpt_dir();
        let mut skip_download = false;
        let mut failure_images_only = false;
        let mut chrome_workers =
            std::thread::available_parallelism().unwrap_or(NonZeroUsize::MIN).min(NonZeroUsize::new(4).unwrap());
        let mut filter = None;
        let mut args = args.into_iter();

        while let Some(arg) = args.next() {
            match arg.as_str() {
                "-h" | "--help" => {
                    print_usage();
                    std::process::exit(0);
                }
                "--ahem-font" => {
                    ahem_font = Some(args.next().ok_or_else(|| anyhow!("--ahem-font requires a path"))?.into());
                }
                "--browser-font" => browser_font = true,
                "--wpt-dir" => {
                    wpt_dir = args.next().ok_or_else(|| anyhow!("--wpt-dir requires a path"))?.into();
                }
                "--skip-download" => skip_download = true,
                "--failure-images-only" => failure_images_only = true,
                "--chrome-workers" => {
                    chrome_workers = args
                        .next()
                        .and_then(|count| count.parse().ok())
                        .ok_or_else(|| anyhow!("--chrome-workers requires a positive integer"))?;
                }
                "--filter" => {
                    filter = Some(args.next().ok_or_else(|| anyhow!("--filter requires a value"))?);
                }
                option if option.starts_with('-') => bail!("unknown option {option}"),
                _ => positional.push(arg.into()),
            }
        }

        let mode = match positional.len() {
            0 => RunMode::AllCss { filter },
            2 => RunMode::Pair { test: positional.remove(0), reference: positional.remove(0) },
            _ => bail!("Usage: wpt [OPTIONS] [TEST.html REF.html]"),
        };

        Ok(Self { mode, ahem_font, browser_font, wpt_dir, skip_download, failure_images_only, chrome_workers })
    }
}

fn print_usage() {
    println!(
        "Usage: wpt [OPTIONS] [TEST.html REF.html]\n\
         \n\
         With no positional args, downloads WPT if needed and runs CSS reftests.\n\
         \n\
         Options:\n\
           --wpt-dir PATH       WPT checkout path (default: tests/wpt/{DEFAULT_WPT_DIR_NAME})\n\
           --skip-download      Do not auto-clone WPT when missing\n\
           --filter TEXT        Only run CSS reftests whose path contains TEXT\n\
           --failure-images-only  Save PNGs only for failed or errored tests\n\
           --chrome-workers N  Limit concurrent Chrome sessions (default: up to 4)\n\
           --browser-font       Honor CSS font-family and let the browser resolve fonts\n\
           --ahem-font PATH     Override Ahem.ttf path"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failure_images_only_is_opt_in() {
        assert!(!Args::parse_from([]).unwrap().failure_images_only);
        let args = Args::parse_from(["--failure-images-only", "--filter", "CSS2"].map(String::from)).unwrap();
        assert!(args.failure_images_only);
        assert!(matches!(args.mode, RunMode::AllCss { filter: Some(filter) } if filter == "CSS2"));
    }

    #[test]
    fn chrome_worker_count_must_be_positive() {
        let args = Args::parse_from(["--chrome-workers", "2"].map(String::from)).unwrap();
        assert_eq!(args.chrome_workers.get(), 2);
        assert!(Args::parse_from(["--chrome-workers", "0"].map(String::from)).is_err());
        assert!(Args::parse_from([String::from("--chrome-workers")]).is_err());
    }
}
