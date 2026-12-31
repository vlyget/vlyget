//! Installing and updating, one app or several. `install`, `update` and `import` all end up here.

use crate::args::Args;
use crate::show::Screen;
use serde_json::{Map, Value, json};
use std::path::PathBuf;
use vlyget_core::app::Status;
use vlyget_core::catalog::{Advice, Catalog};
use vlyget_core::github::{self, Repo};
use vlyget_core::header::Header;
use vlyget_core::install::{Look, Options, Situation};
use vlyget_core::online::Download;
use vlyget_core::places::OWN_ID;
use vlyget_core::{Error, Kind, Package, Result, Version, VlyGet};

#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    File(PathBuf),
    Name(String, Option<Version>),
    Address(Repo, Option<Version>),
    /// It can't be any of them. The others can still be installed.
    Wrong(String),
}

/// One thing to install.
#[derive(Debug, Clone)]
pub struct Job {
    /// As it was typed.
    pub label: String,
    pub source: Source,
    /// Whether to take the newest version if the wanted one can't be had.
    pub or_newest: bool,
    /// Whether what GitHub said a moment ago will do.
    pub is_known: bool,
}

impl Job {
    pub fn new(label: impl Into<String>, source: Source) -> Self {
        Self { label: label.into(), source, or_newest: false, is_known: false }
    }

    /// `driftglass`, `https://github.com/driftglass-tb/driftglass` or `driftglass-0.5.2.vly`. The first two can
    /// have a version, as in `driftglass@0.5.2`.
    pub fn read(text: &str) -> Self {
        let is_file = text.to_lowercase().ends_with(".vly");
        if github::is_address(text) && !(is_file && !text.contains("://")) {
            let (address, version) = match text.rsplit_once('@') {
                Some((address, version)) if !version.contains('/') => (address, Some(version.parse::<Version>())),
                _ => (text, None),
            };
            let source = version.transpose().and_then(|version| Ok(Source::Address(address.parse()?, version)));
            return Self::new(text, source.unwrap_or_else(Source::Wrong));
        }
        if is_file || text.contains(['\\', '/']) {
            return Self::new(text, Source::File(text.into()));
        }
        let (id, version) = match text.split_once('@') {
            Some((id, version)) => (id, Some(version.parse::<Version>())),
            None => (text, None),
        };
        let source = version.transpose().and_then(|version| {
            vlyget_core::names::check_id(id)?;
            Ok(Source::Name(id.into(), version))
        });
        Self::new(text, source.unwrap_or_else(Source::Wrong))
    }

    pub fn named(id: &str, version: Option<Version>) -> Self {
        Self::new(id, Source::Name(id.into(), version))
    }
}

enum Holder {
    File(Box<Package>),
    Download(Box<Download>),
}

impl Holder {
    fn package(&self) -> &Package {
        match self {
            Holder::File(package) => package,
            Holder::Download(download) => &download.package,
        }
    }
}

enum Ready {
    Go {
        holder: Holder,
        options: Options,
    },
    /// Nothing to do, and that's fine.
    Already(Version),
}

/// What happened to a job. For `import`, which pins some of them afterwards.
pub struct Done {
    pub label: String,
    pub is_ok: bool,
}

/// Shows what would happen for all of them, asks once, and does it. One that fails doesn't stop the others.
pub fn run(vlyget: &VlyGet, args: &Args, jobs: Vec<Job>, screen: &mut Screen) -> Result<Vec<Done>> {
    let is_named = |job: &Job| matches!(job.source, Source::Name(..));
    let is_online = |job: &Job| matches!(job.source, Source::Address(..));
    let catalog = jobs.iter().any(is_named).then(|| vlyget.recent_catalog(screen));
    if catalog.is_none() && jobs.iter().any(is_online) {
        vlyget.catalog_if_possible(screen)?;
    }
    let is_only = jobs.len() == 1;
    let mut results: Vec<(String, Map<String, Value>, Result<()>)> = Vec::new();
    let mut ready = Vec::new();
    for job in jobs {
        let mut json = Map::new();
        let prepared = prepare(vlyget, args, &job, catalog.as_ref(), is_only, &mut json, screen);
        let index = results.len();
        let result = match prepared {
            Ok(Ready::Go { holder, options }) => {
                ready.push((index, holder, options));
                Ok(())
            }
            Ok(Ready::Already(version)) => {
                json.insert("action".into(), "none".into());
                json.insert("version".into(), version.to_string().into());
                Ok(())
            }
            Err(error) => {
                if !is_only {
                    screen.problem(&job.label, &error);
                }
                Err(error)
            }
        };
        results.push((job.label, json, result));
    }

    if args.dry_run {
        screen.set("dryRun", true.into());
        screen.say("\nThis was only a look. Nothing was changed.");
    } else if !ready.is_empty() {
        let is_older = ready.iter().any(|(_, _, options)| options.older && !args.allow_older);
        let is_approved = |package: &Package| vlyget.is_approved(&package.header.id, package.source.as_ref());
        let are_approved = ready.iter().all(|(_, holder, _)| is_approved(holder.package()));
        let question = match &ready[..] {
            [(index, ..)] => {
                let action = results[*index].1.get("action").and_then(Value::as_str).unwrap_or("install");
                format!("\n{}{}?", action[..1].to_uppercase(), &action[1..])
            }
            more => format!("\nCarry on with these {} apps?", more.len()),
        };
        if !args.yes && !screen.ask(&question, are_approved && !is_older)? {
            return Err(crate::stopped());
        }
        let mut path_changed = false;
        for (index, holder, options) in ready {
            let (label, json, result) = &mut results[index];
            let name = holder.package().header.name.clone();
            match vlyget.install(holder.package(), options, screen) {
                Ok(installed) => {
                    json.insert("from".into(), installed.from.map(|from| from.to_string()).into());
                    json.insert("reopened".into(), installed.reopened.into());
                    path_changed |= installed.path_changed;
                    let reopened = if installed.reopened { ", and running again" } else { "" };
                    screen.say(format!("{name} {} is installed{reopened}.", installed.version));
                }
                Err(error) => {
                    if !is_only {
                        screen.problem(label, &error);
                    }
                    *result = Err(error);
                }
            }
        }
        if path_changed {
            screen.say("Open a new terminal to use its commands.");
        }
    }
    summarize(results, screen)
}

/// The JSON for each, and one error for all that failed.
fn summarize(results: Vec<(String, Map<String, Value>, Result<()>)>, screen: &mut Screen) -> Result<Vec<Done>> {
    let mut list = Vec::new();
    let mut done = Vec::new();
    let mut errors: Vec<(String, Error)> = Vec::new();
    for (label, mut json, result) in results {
        json.insert("target".into(), label.clone().into());
        json.insert("ok".into(), result.is_ok().into());
        done.push(Done { label: label.clone(), is_ok: result.is_ok() });
        if let Err(error) = result {
            json.insert("error".into(), crate::show::error_json(&error));
            errors.push((label, error));
        }
        list.push(Value::Object(json));
    }
    screen.set("results", list.into());
    screen.failed = match &errors[..] {
        [] => None,
        [(_, only)] if done.len() == 1 => Some(only.clone()),
        [(_, first), ..] => {
            // If they all failed in the same way, that's what the exit code says.
            let kind = if errors.iter().all(|(_, error)| error.kind == first.kind) { first.kind } else { Kind::Failed };
            let names: Vec<&str> = errors.iter().map(|(label, _)| label.as_str()).collect();
            let good = done.len() - errors.len();
            let what = format!("{} of {} didn't work: {}.", errors.len(), done.len(), names.join(", "));
            let error = Error::new(kind, what, "Each has its own message.");
            Some(if good > 0 { error.with_changed(format!("The other {good} are fine.")) } else { error })
        }
    };
    Ok(done)
}

fn prepare(
    vlyget: &VlyGet,
    args: &Args,
    job: &Job,
    catalog: Option<&Result<Catalog>>,
    is_only: bool,
    json: &mut Map<String, Value>,
    screen: &mut Screen,
) -> Result<Ready> {
    let mut options = Options {
        force: args.force,
        older: args.allow_older,
        repair: args.repair,
        keep_both: args.keep_both,
        keep_apps: false,
    };
    // Someone who's there gets asked. A script has to say it.
    let can_ask_older = is_only && !args.yes && !args.dry_run && screen.can_ask();
    let holder = match &job.source {
        Source::Wrong(problem) => {
            let next = "Use a name, the address of a repository on GitHub, or the path of a .vly file.";
            return Err(Error::new(Kind::Usage, format!("{problem}."), next));
        }
        Source::File(path) => Holder::File(Box::new(vlyget.open(path)?)),
        Source::Name(id, version) => {
            // An app that's installed already has its place, and may not be in the catalog.
            let installed = vlyget.status(id).ok().and_then(|status| status.app.active.source);
            let repo = match (installed, catalog) {
                (Some(repo), _) => repo,
                (None, Some(Err(error))) => return Err(error.clone()),
                (None, Some(Ok(catalog))) => {
                    catalog.app(id).map(|app| app.repo.clone()).ok_or_else(|| not_in_catalog(id))?
                }
                (None, None) => unreachable!("there's a catalog if there's a name"),
            };
            match online(vlyget, job, &repo, Some(id), *version, options, json, screen)? {
                Online::Already(version) => return Ok(Ready::Already(version)),
                Online::Got(download) => Holder::Download(download),
            }
        }
        Source::Address(repo, version) => {
            // Its ID is only known without a download if it's in the catalog or installed.
            let is_it = |status: &Status| status.app.active.source.as_ref() == Some(repo);
            let id = vlyget.list()?.into_iter().find(is_it).map(|status| status.id);
            match online(vlyget, job, repo, id.as_deref(), *version, options, json, screen)? {
                Online::Already(version) => return Ok(Ready::Already(version)),
                Online::Got(download) => Holder::Download(download),
            }
        }
    };

    let package = holder.package();
    let header = &package.header;
    json.insert("app".into(), json!({ "id": header.id, "name": header.name }));
    json.insert("version".into(), header.version.to_string().into());
    options.older |= can_ask_older && matches!(vlyget.look(package)?.situation, Situation::Older(_));
    let look = vlyget.preview(package, options)?;
    if args.dry_run {
        package.check()?;
    }
    describe(vlyget, package, &look, json, screen);
    look.setup.warnings.iter().for_each(|warning| {
        // While installing, the core says these itself.
        if args.dry_run {
            screen.warn(warning);
        }
    });
    Ok(Ready::Go { holder, options })
}

enum Online {
    Already(Version),
    Got(Box<Download>),
}

/// Downloads the right version, unless it's installed.
#[allow(clippy::too_many_arguments)]
fn online(
    vlyget: &VlyGet,
    job: &Job,
    repo: &Repo,
    id: Option<&str>,
    version: Option<Version>,
    options: Options,
    json: &mut Map<String, Value>,
    screen: &mut Screen,
) -> Result<Online> {
    let releases = if job.is_known { vlyget.known_releases(repo) } else { vlyget.releases(repo, screen)? };
    let release = match vlyget.choose(repo, &releases, version) {
        Err(error) if job.or_newest && matches!(error.kind, Kind::NotFound | Kind::Blocked) => {
            let newest = vlyget.choose(repo, &releases, None)?;
            screen.warn(&format!("{} The newest version is used instead.", error.what));
            newest
        }
        release => release?,
    };
    // Setting up a PC again shouldn't fail because something is there already.
    if let Some(status) = id.and_then(|id| vlyget.status(id).ok())
        && let Some(installed) = status.version()
        && !status.is_damaged()
        && !options.repair
        && !options.older
        && (installed == release.version
            || version.is_none() && installed > release.version && !status.advice.is_blocked())
    {
        let name = &status.app.active.header.name;
        json.insert("app".into(), json!({ "id": status.id, "name": name }));
        screen.say(format!("{name} {installed} is already installed."));
        return Ok(Online::Already(installed));
    }
    Ok(Online::Got(Box::new(vlyget.download(repo, release, screen)?)))
}

pub fn not_in_catalog(id: &str) -> Error {
    Error::new(
        Kind::NotFound,
        format!("The catalog has no app called {id:?}."),
        "To look for one, run: vlyget search. If you have the address of its repository, use that instead of the name.",
    )
}

fn describe(vlyget: &VlyGet, package: &Package, look: &Look, json: &mut Map<String, Value>, screen: &mut Screen) {
    let header: &Header = &package.header;
    let is_file = package.source.is_none();
    let action = match look.situation {
        Situation::New => "install",
        Situation::Update(_) => "update",
        Situation::Same | Situation::Unknown => "repair",
        Situation::Older(_) => "go back",
    };
    let from = match look.situation {
        Situation::Update(from) | Situation::Older(from) => format!("{from} to "),
        _ => String::new(),
    };
    screen.say(format!("\n{} {from}{} ({action})", header.name, header.version));
    screen.say(format!("  {}", header.description));
    let is_approved = vlyget.is_approved(&header.id, package.source.as_ref());
    match &package.source {
        Some(repo) if is_approved => screen.say(format!("  From {repo}, which is in the catalog")),
        Some(repo) => screen.say(format!("  From {repo}")),
        None => screen.say("  From a file"),
    }
    let setup = look.setup.describe(&vlyget.places, header);
    screen.say("  VlyGet will:");
    if look.is_running {
        screen.say(format!("  - Close {}, which is running, and open it again", header.name));
    }
    setup.iter().for_each(|line| screen.say(format!("  - {line}")));
    if !header.changes.is_empty() {
        screen.say("  What the app does, according to its developer:");
        header.changes.iter().for_each(|line| screen.say(format!("  - {line}")));
    }
    if matches!(look.situation, Situation::Older(_)) {
        screen.warn(&format!("Newer settings of {} may not work in the older version.", header.name));
    }
    if !is_approved && header.id != OWN_ID {
        screen.warn(&match &package.source {
            Some(_) => format!(
                "{} isn't in the catalog, so nobody checked it for VlyGet. Only install it if you trust who made it.",
                header.name
            ),
            None => format!(
                "VlyGet can't tell who made this file. Only install {} if you trust where you got it.",
                header.name
            ),
        });
    }
    match &look.catalog {
        Advice::Newer(newer) if is_file => screen.warn(&format!(
            "There's a newer version of {}, {newer}. To get that one: vlyget install {}",
            header.name, header.id
        )),
        // The installer of VlyGet does this before there can be a catalog.
        Advice::Unchecked(why) if is_file && header.id != OWN_ID => {
            screen.warn(&format!("VlyGet couldn't check whether this version is outdated or blocked: {why}."))
        }
        _ => {}
    }
    json.insert("action".into(), action.into());
    json.insert("repo".into(), json!(package.source));
    json.insert("approved".into(), is_approved.into());
    json.insert("isRunning".into(), look.is_running.into());
    json.insert("setup".into(), setup.into());
    json.insert("changes".into(), header.changes.clone().into());
}
