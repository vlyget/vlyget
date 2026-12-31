//! For the developer: creates keys, makes signed packages and the signed catalog, and checks them. It never
//! uploads anything.

mod catalog;
mod key;
mod pack;
mod site;

use lexopt::prelude::*;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use vlyget_core::envelope::hex;
use vlyget_core::time::{Day, Time};
use vlyget_core::trust::{Purpose, Trust};
use vlyget_core::{Error, Kind, Package, Result, Version};

const HELP: &str = "\
Makes signed packages and the catalog for VlyGet. It never uploads anything.

vlyget-publish keygen --kind package|catalog --out FILE.vlykey [--owner NAME]
    Creates a private key that's protected with a passphrase. Do this once for each kind.

vlyget-publish pack FOLDER --key FILE.vlykey [--manifest vlyget.json] [--version 1.2.3] [--out FILE.vly]
    Turns the files of an app into a signed package. Without --manifest it uses vlyget.json in
    FOLDER, and --version takes the place of the version in there.

vlyget-publish add URL [--exe URL] [--keywords a,b] [--released 2027-01-31]
    Downloads a published package, checks it, and adds it to the draft of the catalog. --exe is where
    the app's program is published on its own, for the website.

vlyget-publish withdraw APP VERSION --reason TEXT
    Marks a version as withdrawn in the draft, so that nobody installs it any more.

vlyget-publish sign-catalog --key FILE.vlykey [--days 90] [--serial 1]
    Shows what changed since the last catalog, and signs the draft once you agree. Only the first
    catalog needs --serial.

vlyget-publish site --out FOLDER
    Makes the website from the signed catalog.

vlyget-publish verify FILE
    Checks a package or a catalog in the same way as VlyGet does.

add, withdraw, sign-catalog and site use the folder \"catalog\", or the one after --catalog.
";

#[derive(Default)]
struct Args {
    command: Option<String>,
    path: Option<PathBuf>,
    second: Option<String>,
    catalog: Option<PathBuf>,
    exe: Option<String>,
    keywords: Option<String>,
    released: Option<Day>,
    reason: Option<String>,
    days: Option<u32>,
    serial: Option<u64>,
    kind: Option<String>,
    owner: Option<String>,
    key: Option<PathBuf>,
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
            Long("kind") => args.kind = Some(parser.value()?.string()?),
            Long("owner") => args.owner = Some(parser.value()?.string()?),
            Long("key") => args.key = Some(parser.value()?.into()),
            Long("manifest") => args.manifest = Some(parser.value()?.into()),
            Long("version") => args.version = Some(parser.value()?.parse()?),
            Long("catalog") => args.catalog = Some(parser.value()?.into()),
            Long("exe") => args.exe = Some(parser.value()?.string()?),
            Long("keywords") => args.keywords = Some(parser.value()?.string()?),
            Long("released") => args.released = Some(parser.value()?.parse()?),
            Long("reason") => args.reason = Some(parser.value()?.string()?),
            Long("days") => args.days = Some(parser.value()?.parse()?),
            Long("serial") => args.serial = Some(parser.value()?.parse()?),
            Long("out") => args.out = Some(parser.value()?.into()),
            Value(value) if args.command.is_none() => args.command = Some(value.string()?),
            Value(value) if args.path.is_none() => args.path = Some(value.into()),
            Value(value) if args.second.is_none() => args.second = Some(value.string()?),
            _ => return Err(arg.unexpected()),
        }
    }
    Ok(args)
}

fn run(args: Args) -> Result<()> {
    let folder = args.catalog.clone().unwrap_or("catalog".into());
    let first = || args.path.as_deref().ok_or_else(|| usage("What should it be about?"));
    match args.command.as_deref() {
        None | Some("help") => {
            print!("{HELP}");
            Ok(())
        }
        Some("keygen") => keygen(&args),
        Some("pack") => pack(&args),
        Some("add") => catalog::add(
            &folder,
            first()?.to_str().unwrap_or_default(),
            args.exe.as_deref(),
            args.keywords.as_deref(),
            args.released.unwrap_or_else(|| Time::now().day()),
        ),
        Some("withdraw") => {
            let version = args.second.as_deref().ok_or_else(|| usage("Which version?"))?;
            let version = version.parse().map_err(|problem| usage(format!("{problem}.")))?;
            let reason = args.reason.as_deref().ok_or_else(|| usage("Use --reason to say why."))?;
            catalog::withdraw(&folder, first()?.to_str().unwrap_or_default(), version, reason)
        }
        Some("sign-catalog") => {
            let key = args.key.as_ref().ok_or_else(|| usage("Use --key to say which key to sign with."))?;
            catalog::sign(&folder, key, args.days.unwrap_or(90), args.serial)
        }
        Some("site") => {
            let out = args.out.as_ref().ok_or_else(|| usage("Use --out to say where the website should go."))?;
            site::make(&folder, out)
        }
        Some("verify") => verify(first()?),
        Some(other) => Err(usage(format!("There's no command {other:?}."))),
    }
}

fn keygen(args: &Args) -> Result<()> {
    let kind = args
        .kind
        .as_deref()
        .and_then(Purpose::from_name)
        .ok_or_else(|| usage("Use --kind package or --kind catalog."))?;
    let out = args.out.as_ref().ok_or_else(|| usage("Use --out to say where the key should go."))?;
    let out = if out.extension().is_some_and(|extension| extension == "vlykey") {
        out.clone()
    } else {
        with_extension(out, "vlykey")
    };
    let owner = args.owner.as_deref().unwrap_or("vlyth");
    vlyget_core::names::check_text("owner", owner, 64).map_err(|problem| usage(format!("{problem}.")))?;
    let key = key::generate(&out, kind, owner)?;
    println!("Created {}", out.display());
    println!("\nMake a backup of it now, and keep the passphrase somewhere else. docs/keys.md explains how.");
    println!("\nTo make VlyGet trust it, add this line to crates/vlyget-core/trusted-keys.txt. It's public:\n");
    println!("{} {} {}", kind.name(), hex(&key.public), key.owner);
    Ok(())
}

fn with_extension(path: &Path, extension: &str) -> PathBuf {
    let mut path = path.as_os_str().to_owned();
    path.push(".");
    path.push(extension);
    path.into()
}

fn pack(args: &Args) -> Result<()> {
    let folder = args.path.as_ref().ok_or_else(|| usage("Which folder has the app?"))?;
    let key_path = args.key.as_ref().ok_or_else(|| usage("Use --key to say which key to sign with."))?;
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
    let key = key::Key::open(key_path, Purpose::Package)?;
    let bytes = prepared.sign(&key)?;
    vlyget_core::record::write_file(&out, &bytes)
        .map_err(|error| Error::failed(format!("Could not write {}: {error}", out.display()), ""))?;

    println!("\nCreated {}, signed by {}", out.display(), key.public.owner);
    println!("  Size    {} bytes", bytes.len());
    println!("  SHA-256 {}", vlyget_core::package::hash(&bytes[..]).unwrap_or_default());
    let trust = Trust::built_in();
    if trust.has(&key.public) {
        Package::open(&out, &trust)?.check()?;
        println!("  VlyGet accepts it");
        println!("\nTo publish it:");
        println!("  1. Upload {} to the release of this version on {}", out.display(), header.homepage);
        println!("  2. vlyget-publish add <its public address>");
    } else {
        eprintln!("\nWarning: this VlyGet doesn't trust the key {} yet, so it can't install this.", key.public.id());
        eprintln!("Add the key to crates/vlyget-core/trusted-keys.txt and build VlyGet again.");
    }
    Ok(())
}

fn verify(path: &Path) -> Result<()> {
    let mut start = [0; 6];
    let is_catalog = std::fs::File::open(path).and_then(|mut file| file.read_exact(&mut start)).is_ok()
        && start == *Purpose::Catalog.magic();
    if is_catalog {
        return catalog::verify(path);
    }
    let package = Package::open(path, &Trust::built_in())?;
    package.check()?;
    let header = &package.header;
    println!("{} is good. VlyGet would install it.", path.display());
    println!("  App       {} {} ({})", header.name, header.version, header.id);
    println!("  Signed by {}", package.signed_by);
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
