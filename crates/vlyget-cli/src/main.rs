//! `vlyget` in the terminal.

mod args;
mod show;

use args::Args;
use serde_json::json;
use show::Screen;
use std::path::Path;
use std::process::ExitCode;
use vlyget_core::app::{Actual, Status};
use vlyget_core::header::Header;
use vlyget_core::install::{Installed, Look, Options, Situation};
use vlyget_core::{Error, Kind, Places, Result, VlyGet};

fn main() -> ExitCode {
    let args = match Args::read() {
        Ok(args) => args,
        Err(error) => {
            // Even then, whoever asked for JSON gets it.
            let is_json = std::env::args().any(|arg| arg == "--json");
            return Screen::new(is_json, false).finish(Err(error));
        }
    };
    let mut screen = Screen::new(args.json, args.quiet);
    let result = run(&args, &mut screen);
    let code = screen.finish(result);
    // From Windows' settings, for example. Otherwise nobody could read it.
    if !args.yes && !args.json && screen.can_ask() && vlyget_core::windows::system::owns_console() {
        screen.wait_for_enter();
    }
    code
}

fn run(args: &Args, screen: &mut Screen) -> Result<()> {
    if args.command == "help" {
        screen.say(args::HELP.trim_end());
        return Ok(());
    }
    if args.command == "version" {
        let version = env!("CARGO_PKG_VERSION");
        let for_tests = if vlyget_core::places::IS_FOR_TESTS { " (for tests)" } else { "" };
        screen.say(format!("vlyget {version}{for_tests}"));
        screen.set("version", version.into());
        return Ok(());
    }
    let vlyget = VlyGet::new(Places::find()?);
    if ["install", "uninstall", "rollback"].contains(&args.command.as_str()) && !args.dry_run {
        vlyget.recover(screen)?;
    }
    let first = || args.values.first().map(String::as_str).unwrap_or_default();
    match args.command.as_str() {
        "install" => install(&vlyget, args, first(), screen),
        "uninstall" => uninstall(&vlyget, args, first(), screen),
        "rollback" => rollback(&vlyget, args, first(), screen),
        "list" => list(&vlyget, screen),
        "info" => info(&vlyget, first(), screen),
        "inspect" => inspect(&vlyget, first(), screen),
        "unpack" => unpack(&vlyget, first(), &args.values[1], screen),
        _ => unreachable!("reading the arguments checked it"),
    }
}

fn options(args: &Args) -> Options {
    Options { force: args.force, older: args.allow_older, repair: args.repair, keep_both: args.keep_both }
}

fn install(vlyget: &VlyGet, args: &Args, path: &str, screen: &mut Screen) -> Result<()> {
    let is_file = path.to_lowercase().ends_with(".vly") || path.contains(['\\', '/']);
    if !is_file {
        return Err(Error::new(
            Kind::Usage,
            format!("{path:?} isn't a .vly file."),
            "This version can only install from a file, such as: vlyget install driftglass-0.6.0.vly",
        ));
    }
    let package = vlyget.open(Path::new(path))?;
    let header = &package.header;
    let mut options = options(args);
    // Someone who's there gets asked. A script has to say it.
    let is_asked = !args.yes && !args.dry_run && screen.can_ask();
    options.older |= is_asked && matches!(vlyget.look(header)?.situation, Situation::Older(_));
    let look = vlyget.preview(header, options)?;

    let done = match look.situation {
        Situation::New => "Install",
        Situation::Update(_) => "Update",
        Situation::Same | Situation::Unknown => "Repair",
        Situation::Older(_) => "Go back",
    };
    let from = match look.situation {
        Situation::Update(from) | Situation::Older(from) => format!("{from} to "),
        _ => String::new(),
    };
    screen.say(format!("{done}: {} {from}{}", header.name, header.version));
    screen.say(format!("  {}", header.description));
    screen.say(format!("  Signed by {}", package.signed_by));
    let setup = look.setup.describe(&vlyget.places, header);
    describe(&look, header, &setup, screen);
    screen.set("app", json!({ "id": header.id, "name": header.name }));
    screen.set("version", header.version.to_string().into());
    if args.dry_run {
        package.check()?;
        look.setup.warnings.iter().for_each(|warning| screen.warn(warning));
        screen.set("dryRun", true.into());
        screen.set("action", done.to_lowercase().into());
        screen.set("isRunning", look.is_running.into());
        screen.set("setup", setup.into());
        screen.set("changes", header.changes.clone().into());
        screen.say("\nThis was only a look. Nothing was changed.");
        return Ok(());
    }
    let is_older = matches!(look.situation, Situation::Older(_));
    if is_older {
        screen.warn(&format!("Newer settings of {} may not work in the older version.", header.name));
    }
    if !args.yes && !screen.ask(&format!("\n{done}?"), !is_older)? {
        return Err(stopped());
    }
    let installed = vlyget.install(&package, options, screen)?;
    tell(&installed, &header.name, "is installed", screen);
    if installed.path_changed {
        screen.say("Open a new terminal to use its commands.");
    }
    Ok(())
}

fn stopped() -> Error {
    Error::new(Kind::Cancelled, "Stopped, as you asked.", "")
}

fn describe(look: &Look, header: &Header, setup: &[String], screen: &mut Screen) {
    screen.say("\nVlyGet will:");
    if look.is_running {
        screen.say(format!("  - Close {}, which is running, and open it again", header.name));
    }
    setup.iter().for_each(|line| screen.say(format!("  - {line}")));
    if !header.changes.is_empty() {
        screen.say("\nWhat the app does, according to its developer:");
        header.changes.iter().for_each(|line| screen.say(format!("  - {line}")));
    }
}

fn tell(installed: &Installed, name: &str, what: &str, screen: &mut Screen) {
    screen.set("version", installed.version.to_string().into());
    screen.set("from", installed.from.map(|from| from.to_string()).into());
    screen.set("reopened", installed.reopened.into());
    let reopened = if installed.reopened { ", and running again" } else { "" };
    screen.say(format!("{name} {} {what}{reopened}.", installed.version));
}

fn uninstall(vlyget: &VlyGet, args: &Args, id: &str, screen: &mut Screen) -> Result<()> {
    let status = vlyget.status(id)?;
    let header = &status.app.active.header;
    screen.set("app", json!({ "id": id, "name": header.name }));
    screen.say(format!("Uninstall: {} {}", header.name, version_text(&status)));
    let folders: Vec<String> = header.data_folders.clone();
    if args.purge && !folders.is_empty() {
        screen.say(format!("  This also deletes its settings, in {}", folders.join(" and ")));
    }
    if status.is_running {
        screen.say("  It's running, and will be closed.");
    }
    if args.dry_run {
        screen.set("dryRun", true.into());
        screen.set("isRunning", status.is_running.into());
        screen.set("purge", if args.purge { json!(folders) } else { json!([]) });
        screen.say("\nThis was only a look. Nothing was changed.");
        return Ok(());
    }
    if !args.yes && !screen.ask("\nUninstall?", true)? {
        return Err(stopped());
    }
    let removed = vlyget.uninstall(id, args.purge, options(args), screen)?;
    let list = |folders: &[std::path::PathBuf]| -> Vec<String> {
        folders.iter().map(|folder| folder.display().to_string()).collect()
    };
    let (left, purged) = (list(&removed.left), list(&removed.purged));
    screen.say(format!("{} is uninstalled.", removed.name));
    if !left.is_empty() {
        screen.say(format!("Its own files are still in {}", left.join(" and ")));
    }
    screen.set("left", left.into());
    screen.set("purged", purged.into());
    Ok(())
}

fn rollback(vlyget: &VlyGet, args: &Args, id: &str, screen: &mut Screen) -> Result<()> {
    let status = vlyget.status(id)?;
    let target = vlyget.rollback_target(&status)?.kept;
    let name = &status.app.active.header.name;
    screen.set("app", json!({ "id": id, "name": name }));
    screen.say(format!("Go back: {name} {} to {}", version_text(&status), target.version));
    if status.is_running {
        screen.say("  It's running, and will be closed and opened again.");
    }
    if args.dry_run {
        screen.set("dryRun", true.into());
        screen.set("version", target.version.to_string().into());
        screen.set("isRunning", status.is_running.into());
        screen.say("\nThis was only a look. Nothing was changed.");
        return Ok(());
    }
    if !args.yes && !screen.ask("\nGo back?", true)? {
        return Err(stopped());
    }
    let done = vlyget.rollback(id, options(args), screen)?;
    tell(&done, name, "is active again", screen);
    if status.app.active.header.updates_itself() {
        screen.warn(&format!("{name} can update itself, and may do that again."));
    }
    Ok(())
}

fn version_text(status: &Status) -> String {
    status.version().map_or("(unknown version)".into(), |version| version.to_string())
}

/// What's unusual about it.
fn notes(status: &Status) -> Vec<String> {
    let mut notes = Vec::new();
    match status.actual {
        Actual::AsRecorded if status.app.active.updated_itself.is_some() => notes.push("updated itself".into()),
        Actual::AsRecorded => {}
        Actual::UpdatedItself(_) => notes.push(format!("updated itself from {}", status.app.active.version)),
        Actual::Changed => notes.push("changed by something else".into()),
        Actual::Missing => notes.push("its files are missing".into()),
    }
    if status.is_running {
        notes.push("running".into());
    }
    notes
}

fn to_json(status: &Status) -> serde_json::Value {
    let app = &status.app;
    json!({
        "id": status.id,
        "name": app.active.header.name,
        "version": status.version().map(|version| version.to_string()),
        "installedVersion": app.active.version.to_string(),
        "updatedItself": matches!(status.actual, Actual::UpdatedItself(_)) || app.active.updated_itself.is_some(),
        "isDamaged": status.is_damaged(),
        "isRunning": status.is_running,
        "previous": app.previous.as_ref().map(|kept| kept.version.to_string()),
        "installed": app.installed,
    })
}

fn list(vlyget: &VlyGet, screen: &mut Screen) -> Result<()> {
    let all = vlyget.list()?;
    if all.is_empty() {
        screen.say("VlyGet hasn't installed any apps.");
    }
    let width =
        |text: &dyn Fn(&Status) -> String| all.iter().map(|status| text(status).chars().count()).max().unwrap_or(0);
    let (ids, versions) = (width(&|status| status.id.clone()), width(&version_text));
    for status in &all {
        let line = format!("{:ids$}  {:versions$}  {}", status.id, version_text(status), notes(status).join(", "));
        screen.say(line.trim_end());
    }
    screen.set("apps", all.iter().map(to_json).collect::<Vec<_>>().into());
    Ok(())
}

fn info(vlyget: &VlyGet, id: &str, screen: &mut Screen) -> Result<()> {
    let status = vlyget.status(id)?;
    let (app, header) = (&status.app, &status.app.active.header);
    screen.say(format!("{} {}", header.name, version_text(&status)));
    screen.say(format!("  {}", header.description));
    let mut facts = vec![("Homepage", header.homepage.clone()), ("License", header.license.clone())];
    // Nobody signed what an app downloaded by itself.
    let is_as_signed = status.actual == Actual::AsRecorded && app.active.updated_itself.is_none();
    if is_as_signed {
        facts.push(("Signed by", app.active.signed_by.clone()));
    }
    facts.push(("Installed", format!("{} in {}", app.installed.day(), vlyget.places.current(id).display())));
    if let Some(previous) = &app.previous {
        facts.push(("Previous", format!("{} (vlyget rollback {id})", previous.version)));
    }
    if !app.setup.commands.is_empty() {
        facts.push(("Commands", app.setup.commands.keys().cloned().collect::<Vec<_>>().join(", ")));
    }
    if header.updates_itself() {
        facts.push(("Updates", "It can also update itself".into()));
    }
    let notes = notes(&status);
    if !notes.is_empty() {
        facts.push(("State", notes.join(", ")));
    }
    facts.iter().for_each(|(name, value)| screen.say(format!("  {name:<10} {value}")));
    screen.set("app", to_json(&status));
    screen.set("details", json!(header));
    Ok(())
}

fn inspect(vlyget: &VlyGet, path: &str, screen: &mut Screen) -> Result<()> {
    let opened = vlyget.open(Path::new(path)).and_then(|package| package.check().map(|()| package));
    let package = opened.map_err(|error| match error.kind {
        Kind::Untrusted => {
            screen.set("trusted", false.into());
            Error { what: format!("{path} is NOT TRUSTED. {}", error.what), ..error }
        }
        _ => error,
    })?;
    let header = &package.header;
    screen.say(format!(
        "{path} is trusted. It's signed by {}, and every file in it is as it was signed.",
        package.signed_by
    ));
    screen.say(format!("\n{} {} ({})", header.name, header.version, header.id));
    screen.say(format!("  {}", header.description));
    screen.say(format!("  Homepage   {}", header.homepage));
    screen.say(format!("  License    {}", header.license));
    screen.say(format!("  SHA-256    {}", package.sha256()?));
    screen.say(format!(
        "\nFiles ({} in this package, {} installed):",
        show::size(package.size),
        show::size(header.size())
    ));
    header.files.iter().for_each(|file| screen.say(format!("  {:>9}  {}", show::size(file.size), file.path)));
    let setup = vlyget.look(header).map(|look| look.setup.describe(&vlyget.places, header));
    match setup {
        Ok(setup) => {
            screen.say("\nVlyGet would:");
            setup.iter().for_each(|line| screen.say(format!("  - {line}")));
        }
        Err(error) => screen.warn(&error.what),
    }
    if !header.changes.is_empty() {
        screen.say("\nWhat the app does, according to its developer:");
        header.changes.iter().for_each(|line| screen.say(format!("  - {line}")));
    }
    screen.set("trusted", true.into());
    screen.set("signedBy", package.signed_by.clone().into());
    screen.set("sha256", package.sha256()?.into());
    screen.set("size", package.size.into());
    screen.set("details", json!(header));
    Ok(())
}

fn unpack(vlyget: &VlyGet, path: &str, folder: &str, screen: &mut Screen) -> Result<()> {
    let package = vlyget.open(Path::new(path))?;
    package.unpack_for_user(Path::new(folder), screen)?;
    screen.say(format!("Unpacked {} {} to {folder}. It isn't installed.", package.header.name, package.header.version));
    screen.set("folder", folder.into());
    Ok(())
}
