mod fonts;
mod output;
mod scene;
mod svg;

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use anyhow::{Context, Result, bail};
use clap::{Parser, ValueEnum};
use rayon::prelude::*;
use resvg::usvg::fontdb;

#[derive(Copy, Clone, Debug, PartialEq, Eq, ValueEnum)]
enum Format {
    Png,
    Svg,
    Pdf,
}

impl Format {
    fn from_path(path: &Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        Self::from_str(&ext, true).ok()
    }

    fn extension(self) -> &'static str {
        match self {
            Format::Png => "png",
            Format::Svg => "svg",
            Format::Pdf => "pdf",
        }
    }
}

/// Render Excalidraw files to PNG, SVG or PDF.
#[derive(Parser, Debug)]
#[command(version, about)]
struct Cli {
    /// Input .excalidraw file(s). Use "-" to read from stdin.
    #[arg(required = true)]
    inputs: Vec<PathBuf>,

    /// Output file ("-" for stdout). Only valid with a single input.
    /// Defaults to the input path with the format's extension.
    #[arg(short, long)]
    output: Option<PathBuf>,

    /// Output format. Defaults to the output file's extension, else png.
    #[arg(short, long, value_enum)]
    format: Option<Format>,

    /// Scale factor for PNG output.
    #[arg(short, long, default_value_t = 1.0)]
    scale: f64,

    /// Shrink the output to at most this many pixels wide (applied after
    /// --scale; never enlarges). Applies to all formats.
    #[arg(long, value_name = "PX")]
    max_width: Option<f64>,

    /// Padding around the drawing, in pixels.
    #[arg(short, long, default_value_t = 10.0)]
    padding: f64,

    /// Background color (overrides the file's background).
    #[arg(long, conflicts_with = "transparent")]
    background: Option<String>,

    /// Render without a background.
    #[arg(long)]
    transparent: bool,

    /// Render in dark mode.
    #[arg(long)]
    dark: bool,

    /// Don't embed fonts in SVG output (by default the bundled fonts used are
    /// embedded, subset to the characters drawn).
    #[arg(long)]
    no_embed_fonts: bool,

    /// Extra directory to load fonts from (e.g. Excalifont/Virgil). Repeatable.
    #[arg(long = "font-dir", value_name = "DIR")]
    font_dirs: Vec<PathBuf>,
}

fn main() {
    if let Err(e) = run(Cli::parse()) {
        eprintln!("error: {e:#}");
        std::process::exit(1);
    }
}

fn run(cli: Cli) -> Result<()> {
    if cli.output.is_some() && cli.inputs.len() > 1 {
        bail!("--output can only be used with a single input");
    }
    if cli.scale.is_nan() || cli.scale <= 0.0 {
        bail!("--scale must be positive");
    }
    if cli.max_width.is_some_and(|w| w.is_nan() || w <= 0.0) {
        bail!("--max-width must be positive");
    }
    let format = cli
        .format
        .or_else(|| cli.output.as_deref().and_then(Format::from_path))
        .unwrap_or(Format::Png);

    let font_dbs = Fonts {
        dirs: &cli.font_dirs,
        bundled: OnceLock::new(),
        full: OnceLock::new(),
    };

    let failures: Vec<String> = cli
        .inputs
        .par_iter()
        .filter_map(|input| {
            let out_path = match &cli.output {
                Some(p) => p.clone(),
                None if input.as_os_str() == "-" => PathBuf::from("-"),
                None => input.with_extension(format.extension()),
            };
            render_file(&cli, input, &out_path, format, &font_dbs)
                .with_context(|| format!("rendering {}", input.display()))
                .err()
                .map(|e| format!("{e:#}"))
        })
        .collect();

    match failures.as_slice() {
        [] => Ok(()),
        [one] => bail!("{one}"),
        many => {
            for e in many {
                eprintln!("error: {e}");
            }
            bail!("{} of {} files failed", many.len(), cli.inputs.len())
        }
    }
}

/// Font databases, built lazily (at most once each) and shared between threads.
/// Scanning system fonts is the slowest part of a run, so it only happens
/// when a drawing needs something beyond the bundled fonts.
struct Fonts<'a> {
    dirs: &'a [PathBuf],
    bundled: OnceLock<Arc<fontdb::Database>>,
    full: OnceLock<Arc<fontdb::Database>>,
}

impl Fonts<'_> {
    fn get(&self, system: bool) -> Arc<fontdb::Database> {
        let cell = if system { &self.full } else { &self.bundled };
        cell.get_or_init(|| Arc::new(fonts::database(self.dirs, system)))
            .clone()
    }
}

fn render_file(
    cli: &Cli,
    input: &Path,
    out_path: &Path,
    format: Format,
    font_dbs: &Fonts,
) -> Result<()> {
    let json = if input.as_os_str() == "-" {
        let mut s = String::new();
        std::io::stdin().read_to_string(&mut s)?;
        s
    } else {
        std::fs::read_to_string(input).context("cannot read input")?
    };
    let scene = scene::parse(&json).context("invalid .excalidraw file")?;

    let background = if cli.transparent {
        None
    } else {
        Some(
            cli.background
                .clone()
                .or_else(|| scene.app_state.view_background_color.clone())
                .unwrap_or_else(|| "#ffffff".into()),
        )
    };
    let rendered = svg::render(
        &scene,
        &svg::RenderOptions {
            padding: cli.padding,
            background,
            dark: cli.dark,
            scale: if format == Format::Png {
                cli.scale
            } else {
                1.0
            },
            max_width: cli.max_width,
            embed_fonts: format == Format::Svg && !cli.no_embed_fonts,
        },
    );

    let bytes = match format {
        Format::Svg => rendered.into_bytes(),
        Format::Png | Format::Pdf => {
            let db = if rendered.contains("<text") {
                font_dbs.get(fonts::needs_system_fonts(&scene))
            } else {
                Arc::new(fontdb::Database::new())
            };
            let tree = output::parse_svg(&rendered, db)?;
            if format == Format::Png {
                output::png(&tree)?
            } else {
                output::pdf(&tree)?
            }
        }
    };

    if out_path.as_os_str() == "-" {
        std::io::stdout().write_all(&bytes)?;
    } else {
        std::fs::write(out_path, bytes)
            .with_context(|| format!("cannot write {}", out_path.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn cli_definition_is_valid() {
        Cli::command().debug_assert();
    }

    #[test]
    fn format_from_extension() {
        assert_eq!(Format::from_path(Path::new("a.png")), Some(Format::Png));
        assert_eq!(Format::from_path(Path::new("dir/a.SVG")), Some(Format::Svg));
        assert_eq!(Format::from_path(Path::new("a.pdf")), Some(Format::Pdf));
        assert_eq!(Format::from_path(Path::new("a.txt")), None);
        assert_eq!(Format::from_path(Path::new("a")), None);
    }
}
