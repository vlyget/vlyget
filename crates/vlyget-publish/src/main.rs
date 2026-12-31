//! For developers: makes packages and the website, and checks files. It never uploads anything.

mod catalog;
mod pack;
mod site;

use lexopt::prelude::*;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use vlyget_core::{Error, Kind, Package, Result, Version};

const HELP: &str = "\
Makes packages for VlyGet, and its website. It never uploads anything.

vlyget-publish pack FOLDER [--manifest vlyget.json] [--version 1.2.3] [--out FILE.vly]
    Turns the files of an app into a package. Without --manifest it uses vlyget.json in FOLDER, and
    --version takes the place of the version in there.

vlyget-publish verify FILE
    Checks a package or catalog.json in the same way as VlyGet does.

vlyget-publish site --out FOLDER [--catalog catalog.json]
    Makes the website from the catalog.
";

#[derive(Default)]
struct Args {
    command: Option<String>,
    path: Option<PathBuf>,
    catalog: Option<PathBuf>,
    manifest: Option<PathBuf>,
    version: Option<Version>,
    out: Option<PathBuf>,
}

fn usage(what: impl Into<String>) -> Error {
    Error::new(Kind::Usage, what, "To see how it works, run: vlyget-publish --help")
}

fn main() -> ExitCode {
    match read_args().map_err(|error| usage(format!("{error}."))).and_then(run) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(error.kind.exit_code() as u8)
        }
    }
}

fn read_args() -> std::result::Result<Args, lexopt::Error> {
    let mut args = Args::default();
    let mut parser = lexopt::Parser::from_env();
    while let Some(arg) = parser.next()? {
        match arg {
            Short('h') | Long("help") => args.command = Some("help".into()),
            Long("manifest") => args.manifest = Some(parser.value()?.into()),
            Long("version") => args.version = Some(parser.value()?.parse()?),
            Long("catalog") => args.catalog = Some(parser.value()?.into()),
            Long("out") => args.out = Some(parser.value()?.into()),
            Value(value) if args.command.is_none() => args.command = Some(value.string()?),
            Value(value) if args.path.is_none() => args.path = Some(value.into()),
            _ => return Err(arg.unexpected()),
        }
    }
    Ok(args)
}

fn run(args: Args) -> Result<()> {
    match args.command.as_deref() {
        None | Some("help") => {
            print!("{HELP}");
            Ok(())
        }
        Some("pack") => pack(&args),
        Some("site") => {
            let out = args.out.as_ref().ok_or_else(|| usage("Use --out to say where the website should go."))?;
            site::make(args.catalog.as_deref().unwrap_or(Path::new("catalog.json")), out)
        }
        Some("verify") => verify(args.path.as_deref().ok_or_else(|| usage("Which file?"))?),
        Some(other) => Err(usage(format!("There's no command {other:?}."))),
    }
}

fn pack(args: &Args) -> Result<()> {
    let folder = args.path.as_ref().ok_or_else(|| usage("Which folder has the app?"))?;
    let manifest = args.manifest.clone().unwrap_or_else(|| folder.join("vlyget.json"));
    let prepared = pack::prepare(folder, &manifest, args.version)?;
    let header = &prepared.header;
    let out = args.out.clone().unwrap_or_else(|| format!("{}-{}.vly", header.id, header.version).into());
    if out.exists() {
        let what = format!("{} already exists.", out.display());
        return Err(Error::new(
            Kind::Conflict,
            what,
            "Move it away or use --out. A version that's published should never change.",
        ));
    }

    println!("{} {} ({})", header.name, header.version, header.id);
    for file in &header.files {
        println!("  {:>9}  {}", size(file.size), file.path);
    }
    prepared.warnings.iter().for_each(|warning| eprintln!("Warning: {warning}"));
    let bytes = prepared.write()?;
    vlyget_core::record::write_file(&out, &bytes)
        .map_err(|error| Error::failed(format!("Could not write {}: {error}", out.display()), ""))?;

    Package::open(&out)?.check()?;

    println!("\nCreated {}", out.display());
    println!("  Size    {} bytes", bytes.len());
    println!("  SHA-256 {}", vlyget_core::package::hash(&bytes[..]).unwrap_or_default());
    println!("\nTo publish it, attach it to the release v{} of the app's repository on GitHub.", header.version);
    Ok(())
}

fn verify(path: &Path) -> Result<()> {
    if path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("json")) {
        return catalog::verify(path);
    }
    let package = Package::open(path)?;
    package.check()?;
    let header = &package.header;
    println!("{} is good. VlyGet would install it.", path.display());
    println!("  App       {} {} ({})", header.name, header.version, header.id);
    println!("  Size      {} bytes", package.size);
    println!("  SHA-256   {}", package.sha256()?);
    Ok(())
}

fn size(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1_048_576 => format!("{} KB", bytes.div_ceil(1024)),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
    }
}
