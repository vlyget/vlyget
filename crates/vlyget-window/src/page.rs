//! What the window says and which buttons it has. Nothing in here draws anything.

use vlyget_core::app::Status;
use vlyget_core::catalog::Advice;
use vlyget_core::github::Repo;
use vlyget_core::header::Header;
use vlyget_core::install::{Look, Options, Situation, check_pc};
use vlyget_core::{Error, Kind, Package, Version, VlyGet};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Page {
    pub title: String,
    pub subtitle: String,
    pub origin: Option<Origin>,
    /// Shows a warning sign in place of the app's icon.
    pub is_bad: bool,
    pub blocks: Vec<Block>,
    pub has_progress: bool,
    /// The last one is the main one.
    pub buttons: Vec<Button>,
}

/// Where a package comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin {
    pub text: String,
    /// Whether it's from where the catalog says.
    pub is_approved: bool,
}

impl Origin {
    pub fn of(vlyget: &VlyGet, package: &Package) -> Self {
        let is_approved = vlyget.is_approved(&package.header.id, package.source.as_ref());
        let place = |repo: &Repo| format!("github.com/{}/{}", repo.owner, repo.name);
        let text = match &package.source {
            Some(repo) if is_approved => format!("✓ In the catalog, from {}", place(repo)),
            Some(repo) => format!("From {}, not in the catalog", place(repo)),
            None => "From a file".into(),
        };
        Self { text, is_approved }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    Text(String),
    Soft(String),
    Heading(String),
    Bullets(Vec<String>),
    Note { lead: String, text: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Button {
    pub label: String,
    pub action: Action,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Close,
    Cancel,
    /// Starts the app.
    Open,
    Install(Options),
    /// Downloads this version, and shows it.
    Get(Version),
    /// Looks at everything again.
    Again,
    /// Windows' list of installed apps.
    Settings,
}

impl Page {
    /// The lists can be long, so what matters goes above them.
    fn insert_before_lists(&mut self, block: Block) {
        let heading = self.blocks.iter().position(|block| matches!(block, Block::Heading(_)));
        self.blocks.insert(heading.unwrap_or(self.blocks.len()), block);
    }
}

const PLAIN: Options = Options { force: false, older: false, repair: false, keep_both: false, keep_apps: false };
const OLDER: Options = Options { older: true, ..PLAIN };
const REPAIR: Options = Options { repair: true, ..PLAIN };

fn button(label: impl Into<String>, action: Action) -> Button {
    Button { label: label.into(), action }
}

fn note(lead: impl Into<String>, text: impl Into<String>) -> Block {
    Block::Note { lead: lead.into(), text: text.into() }
}

fn sentence(text: &str) -> String {
    format!("{}.", text.trim_end_matches('.'))
}

/// The part that's always the same.
fn start(header: &Header, origin: &Origin, versions: String) -> Page {
    Page {
        title: header.name.clone(),
        subtitle: format!("{versions} · {} · {}", size(header.size()), header.license),
        origin: Some(origin.clone()),
        ..Page::default()
    }
}

/// A good package, and what can be done with it on this PC.
pub fn for_package(vlyget: &VlyGet, package: &Package) -> Page {
    let (header, origin) = (&package.header, Origin::of(vlyget, package));
    let mut page = start(header, &origin, format!("Version {}", header.version));
    let looked = check_pc(header).and_then(|()| vlyget.look(package));
    let look = match looked {
        Ok(look) => look,
        Err(error) => {
            page.blocks = vec![Block::Text(header.description.clone()), note(error.what, error.next)];
            page.buttons = vec![button("Close", Action::Close)];
            return page;
        }
    };
    if let Some((what, next)) = &look.stranger {
        page.blocks = vec![note("This isn't the app that it says", what.as_str()), Block::Text(next.clone())];
        page.buttons = vec![button("Close", Action::Close)];
        return page;
    }
    let status = vlyget.status(&header.id).ok();
    fill(&mut page, header, &look, status.as_ref());
    let can_install = page.buttons.iter().any(|button| matches!(button.action, Action::Install(_)));
    if can_install && !origin.is_approved {
        let text = if package.source.is_some() {
            "Nobody checked this app for VlyGet. Only install it if you trust who made it."
        } else {
            "VlyGet can't tell who made this file. Only install it if you trust where you got it."
        };
        page.insert_before_lists(Block::Text(text.into()));
    }
    page
}

fn fill(page: &mut Page, header: &Header, look: &Look, status: Option<&Status>) {
    let (name, version) = (&header.name, header.version);
    let installed = status.and_then(Status::version);
    let close = || button("Close", Action::Close);
    let open = || button("Open", Action::Open);

    if let Advice::Blocked { reason, instead, is_whole_app } = &look.catalog {
        let what = if *is_whole_app { "This app is blocked" } else { "This version is blocked" };
        page.blocks = vec![note(what, sentence(reason)), Block::Text("It can't be installed.".into())];
        page.buttons = match instead {
            Some(instead) if installed == Some(*instead) && !look.is_damaged => {
                page.blocks.push(Block::Text(format!("You already have {instead}, which is good.")));
                vec![close(), open()]
            }
            Some(instead) => vec![close(), button(format!("Get {instead}"), Action::Get(*instead))],
            None => vec![close()],
        };
        return;
    }
    if let Some(outside) = &look.outside {
        let which = outside.version.as_ref().map_or(name.clone(), |version| format!("{name} {version}"));
        let place = outside.place.as_ref().map_or(String::new(), |place| format!(" It's in {place}."));
        page.blocks = vec![
            note(format!("{which} is already installed, but not by VlyGet"), format!("Remove that copy first.{place}")),
            Block::Text(
                "Apps usually keep their settings when they're removed. You can also install a second copy, but the \
                 two may get in each other's way."
                    .into(),
            ),
        ];
        page.blocks.extend(details(header, look));
        let both = Options { keep_both: true, ..PLAIN };
        page.buttons = vec![
            button("Install a second copy", Action::Install(both)),
            button("Open installed apps", Action::Settings),
        ];
        return;
    }
    let newer = match look.catalog {
        Advice::Newer(newer) if Some(newer) != installed => Some(newer),
        _ => None,
    };
    match look.situation {
        Situation::Older(have) => {
            let bad = status.and_then(|status| match &status.advice {
                Advice::Blocked { reason, .. } => Some(reason),
                _ => None,
            });
            let back = button(format!("Go back to {version}"), Action::Install(OLDER));
            let keep = button(format!("Keep {have}"), Action::Close);
            let settings = format!("Its settings may not work in {version}.");
            if let Some(reason) = bad {
                page.blocks.push(note(format!("Your version, {have}, is blocked"), sentence(reason)));
                page.blocks.push(Block::Text(settings));
                page.buttons = vec![keep, back];
            } else {
                page.blocks.push(note(format!("You have a newer version, {have}"), settings));
                page.buttons = vec![back, keep];
            }
            page.blocks.extend(details(header, look));
        }
        Situation::Unknown => {
            let text = "Something other than VlyGet changed it, so its version isn't known. It may be newer.";
            page.blocks.push(note(format!("{name} is already installed"), text));
            page.blocks.extend(details(header, look));
            page.buttons = vec![
                button(format!("Replace it with {version}"), Action::Install(REPAIR)),
                button("Keep it", Action::Close),
            ];
        }
        Situation::Same if look.is_damaged => {
            page.blocks.push(note(
                "This version is installed, but its files are damaged",
                "Repairing it keeps your settings.",
            ));
            page.blocks.extend(details(header, look));
            page.buttons = vec![close(), button("Repair", Action::Install(REPAIR))];
        }
        Situation::Same => {
            page.blocks.push(Block::Text("This version is already installed.".into()));
            if look.is_running {
                page.blocks.push(Block::Soft(format!("Repairing it closes {name}, and opens it again.")));
            }
            page.buttons = vec![button("Repair", Action::Install(REPAIR)), open()];
        }
        Situation::New | Situation::Update(_) => {
            let mut label = "Install".to_string();
            if let Situation::Update(have) = look.situation {
                page.subtitle =
                    page.subtitle.replacen(&format!("Version {version}"), &format!("{have} → {version}"), 1);
                label = if look.is_running { "Close and update" } else { "Update" }.into();
            }
            page.blocks.push(Block::Text(header.description.clone()));
            page.blocks.extend(details(header, look));
            page.buttons = vec![button(label, Action::Install(PLAIN))];
        }
    }
    if let Some(newer) = newer.filter(|_| !matches!(look.situation, Situation::Older(_) | Situation::Unknown)) {
        page.blocks.insert(0, note(format!("There's a newer version, {newer}"), format!("This file has {version}.")));
        let get = button(format!("Get {newer}"), Action::Get(newer));
        let other = match look.situation {
            Situation::New | Situation::Update(_) => button(format!("Install {version}"), Action::Install(PLAIN)),
            _ => page.buttons.pop().expect("each situation has a button"),
        };
        page.buttons = vec![other, get];
    }
    if let Advice::Unchecked(_) = look.catalog {
        let text = "VlyGet couldn't check whether this version is outdated or blocked.";
        page.insert_before_lists(Block::Soft(text.into()));
    }
}

/// What will happen, and what the developer says about the app.
fn details(header: &Header, look: &Look) -> Vec<Block> {
    let name = &header.name;
    let mut lines = Vec::new();
    if look.is_running {
        lines.push(format!("Close {name}, and open it again afterwards"));
    }
    match look.situation {
        Situation::New => lines.push("Install it for your account only".into()),
        Situation::Update(have) | Situation::Older(have) => lines.push(format!("Keep {have}, so that you can go back")),
        Situation::Same | Situation::Unknown => lines.push("Put every file back as it is in this package".into()),
    }
    if look.situation == Situation::New {
        if look.setup.shortcut.is_some() {
            lines.push(format!("Add {name} to the Start menu"));
        }
    } else {
        lines.push("Leave your settings as they are".into());
    }
    for (command, _) in &look.setup.commands {
        lines.push(format!("Add the terminal command \"{command}\""));
    }
    if look.setup.adds_to_path {
        lines.push("Add VlyGet's folder for commands to your PATH".into());
    }
    if vlyget_core::association::belongs_to(header) {
        lines.push("Open .vly files with VlyGet, unless you chose something else".into());
    }
    if look.situation == Situation::New {
        lines.push("List it in Windows' installed apps".into());
    }
    let mut blocks = vec![Block::Heading("VlyGet will".into()), Block::Bullets(lines)];
    blocks.extend(look.setup.warnings.iter().map(|warning| Block::Soft(warning.clone())));
    if !header.changes.is_empty() {
        blocks.push(Block::Heading("What it changes".into()));
        blocks.push(Block::Soft("In the developer's words. VlyGet doesn't check this.".into()));
        blocks.push(Block::Bullets(header.changes.clone()));
    }
    blocks
}

/// While something happens. `step` changes as it goes on.
pub fn working(header: &Header, origin: &Origin, step: &str) -> Page {
    Page {
        blocks: vec![Block::Text(step.into())],
        has_progress: true,
        buttons: vec![button("Cancel", Action::Cancel)],
        ..start(header, origin, format!("Version {}", header.version))
    }
}

pub fn done(header: &Header, origin: &Origin, reopened: bool, warnings: &[String]) -> Page {
    let text = match (reopened, header.shortcut) {
        (true, _) => "Installed, and running again.",
        (false, true) => "Installed. You'll find it in the Start menu.",
        (false, false) => "Installed.",
    };
    let mut blocks = vec![Block::Text(text.into())];
    blocks.extend(warnings.iter().map(|warning| Block::Soft(warning.clone())));
    let close = button("Close", Action::Close);
    let buttons = if reopened { vec![close] } else { vec![close, button("Open", Action::Open)] };
    Page { blocks, buttons, ..start(header, origin, format!("Version {}", header.version)) }
}

/// For a package that has a damaged file in it.
pub fn damaged(file: &str) -> Page {
    refused(file, &Error::damaged("A file in this package is damaged."))
}

/// For a file that's damaged or isn't a package. Nothing that the file says about itself is shown.
pub fn refused(file: &str, error: &Error) -> Page {
    let is_damaged = error.kind == Kind::Damaged;
    Page {
        title: if is_damaged { "This file can't be installed" } else { "This file can't be opened" }.into(),
        subtitle: file.into(),
        is_bad: true,
        blocks: vec![
            Block::Text(error.what.clone()),
            Block::Text("Nothing on your PC was changed.".into()),
            Block::Soft(error.next.clone()),
        ],
        buttons: vec![button("Close", Action::Close)],
        ..Page::default()
    }
}

/// Something went wrong with a good package.
pub fn failed(header: &Header, origin: &Origin, error: &Error) -> Page {
    let changed = error.changed.clone().unwrap_or("Nothing was changed.".into());
    // Those are about options in the terminal.
    let next = match error.kind {
        Kind::AppRunning => format!("Close {} yourself, save your work, and try again.", header.name),
        _ if error.next.contains("--") => String::new(),
        _ => error.next.clone(),
    };
    let mut blocks = vec![note("That didn't work", error.what.clone()), Block::Text(changed), Block::Text(next)];
    blocks.retain(|block| *block != Block::Text(String::new()));
    Page {
        blocks,
        buttons: vec![button("Close", Action::Close), button("Try again", Action::Again)],
        ..start(header, origin, format!("Version {}", header.version))
    }
}

fn size(bytes: u64) -> String {
    match bytes {
        0..1_048_576 => format!("{} KB", bytes.div_ceil(1024)),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlyget_core::Silent;
    use vlyget_core::github::Release;
    use vlyget_core::testkit::{self, Folder, details, listed, package, prepare};
    use vlyget_core::windows::registry::{self, Value};

    const V1: Version = Version(1, 0, 0);
    const V2: Version = Version(2, 0, 0);
    const V3: Version = Version(3, 0, 0);

    struct Pc {
        vlyget: VlyGet,
        folder: Folder,
    }

    impl Pc {
        fn new(name: &str) -> Self {
            let folder = Folder::new(name);
            let places = folder.places();
            prepare(&places);
            std::fs::create_dir_all(&places.root).unwrap();
            Self { vlyget: VlyGet::new(places), folder }
        }
        fn package(&self, version: Version) -> Package {
            let path = self.folder.join(format!("{version}.vly"));
            if !path.exists() {
                std::fs::write(&path, package(&details("app", version), &[("app.exe", b"MZ")])).unwrap();
            }
            self.vlyget.open(&path).unwrap()
        }
        fn install(&self, version: Version) {
            self.vlyget.install(&self.package(version), PLAIN, &mut Silent).unwrap();
        }
        /// Saves a catalog and releases with these versions, of which some can be blocked.
        fn catalog(&self, versions: &[(Version, Option<&str>)]) {
            let mut app = listed("app");
            let blocked = versions.iter().filter_map(|(version, why)| Some((*version, why.as_ref()?.to_string())));
            app.blocked_versions = blocked.collect();
            std::fs::write(self.vlyget.places.catalog(), testkit::catalog(&[app])).unwrap();
            let mut releases: Vec<_> = versions
                .iter()
                .map(|(version, _)| Release {
                    version: *version,
                    url: "https://example.com/a.vly".into(),
                    size: 1,
                    sha256: None,
                    released: "2027-01-01".parse().unwrap(),
                })
                .collect();
            releases.sort_by_key(|release| std::cmp::Reverse(release.version));
            let seen = std::collections::BTreeMap::from([("https://github.com/tests/app", releases)]);
            std::fs::write(self.vlyget.places.releases(), serde_json::to_vec(&seen).unwrap()).unwrap();
        }
        fn page(&self, version: Version) -> Page {
            for_package(&self.vlyget, &self.package(version))
        }
        /// The labels of the buttons, and what the main one does.
        fn buttons(&self, version: Version) -> (Vec<String>, Action) {
            let page = self.page(version);
            let labels = page.buttons.iter().map(|button| button.label.clone()).collect();
            (labels, page.buttons.last().unwrap().action)
        }
    }

    fn labels(labels: &[&str]) -> Vec<String> {
        labels.iter().map(|label| label.to_string()).collect()
    }

    fn says(page: &Page, text: &str) -> bool {
        format!("{:?}", page.blocks).contains(text)
    }

    #[test]
    fn the_main_button_fits_the_situation() {
        let pc = Pc::new("situations");
        pc.catalog(&[(V1, None), (V2, None)]);
        assert_eq!(pc.buttons(V2), (labels(&["Install"]), Action::Install(PLAIN)));
        assert!(says(&pc.page(V2), "Writes a small file") && says(&pc.page(V2), "Add Dummy app to the Start menu"));
        assert_eq!(pc.buttons(V1), (labels(&["Install 1.0.0", "Get 2.0.0"]), Action::Get(V2)));

        pc.install(V1);
        assert_eq!(pc.buttons(V2), (labels(&["Update"]), Action::Install(PLAIN)));
        assert!(pc.page(V2).subtitle.starts_with("1.0.0 → 2.0.0"));
        assert_eq!(pc.buttons(V1), (labels(&["Open", "Get 2.0.0"]), Action::Get(V2)));
        pc.install(V2);
        assert_eq!(pc.buttons(V2), (labels(&["Repair", "Open"]), Action::Open));
        assert_eq!(pc.buttons(V1), (labels(&["Go back to 1.0.0", "Keep 2.0.0"]), Action::Close));
        assert!(says(&pc.page(V1), "may not work in 1.0.0"));

        std::fs::write(pc.vlyget.places.current("app").join("app.exe"), "damaged").unwrap();
        assert_eq!(pc.buttons(V2), (labels(&["Close", "Repair"]), Action::Install(REPAIR)));
    }

    #[test]
    fn blocked_versions() {
        let pc = Pc::new("blocked");
        pc.catalog(&[(V1, None), (V2, Some("It's broken")), (V3, Some("Too"))]);
        assert_eq!(pc.buttons(V2), (labels(&["Close", "Get 1.0.0"]), Action::Get(V1)));
        assert!(says(&pc.page(V2), "It's broken"));
        pc.catalog(&[(V2, Some("It's broken"))]);
        assert_eq!(pc.buttons(V2), (labels(&["Close"]), Action::Close));

        // Someone who has a blocked version shouldn't be told to keep it.
        std::fs::remove_file(pc.vlyget.places.catalog()).unwrap();
        pc.install(V2);
        pc.catalog(&[(V1, None), (V2, Some("It's broken"))]);
        assert_eq!(pc.buttons(V1), (labels(&["Keep 2.0.0", "Go back to 1.0.0"]), Action::Install(OLDER)));
        pc.catalog(&[(V1, Some("Too")), (V2, None)]);
        assert_eq!(pc.buttons(V1), (labels(&["Close", "Open"]), Action::Open));
        std::fs::write(pc.vlyget.places.current("app").join("app.exe"), "damaged").unwrap();
        assert_eq!(pc.buttons(V1), (labels(&["Close", "Get 2.0.0"]), Action::Get(V2)));
    }

    #[test]
    fn what_cant_be_checked_or_is_in_the_way() {
        let pc = Pc::new("others");
        assert!(says(&pc.page(V1), "couldn't check"), "there's no catalog");
        let key = format!("{}\\Dummy", pc.vlyget.places.uninstall_keys());
        registry::write(&key, "DisplayName", &Value::text("Dummy app")).unwrap();
        let (buttons, main) = pc.buttons(V1);
        assert_eq!((buttons, main), (labels(&["Install a second copy", "Open installed apps"]), Action::Settings));
        assert!(says(&pc.page(V1), "not by VlyGet"));
    }

    #[test]
    fn a_damaged_file_says_nothing_about_itself() {
        let page = refused("a.vly", &Error::damaged("It is damaged."));
        assert!(page.is_bad && page.origin.is_none() && says(&page, "Nothing on your PC was changed"));
        assert_eq!(page.buttons, [button("Close", Action::Close)]);
    }

    #[test]
    fn it_says_where_an_app_is_from() {
        let pc = Pc::new("origin");
        pc.catalog(&[(V1, None)]);
        let page = pc.page(V1);
        assert!(says(&page, "can't tell who made this file") && !page.origin.unwrap().is_approved);
        let mut package = pc.package(V1);
        package.source = Some(testkit::repo("app"));
        let page = for_package(&pc.vlyget, &package);
        assert!(!says(&page, "trust") && page.origin.unwrap().is_approved);
        package.source = Some(testkit::repo("other"));
        let page = for_package(&pc.vlyget, &package);
        assert!(!page.origin.as_ref().unwrap().is_approved && says(&page, "ID of another app"), "{page:?}");
        assert_eq!(page.buttons, [button("Close", Action::Close)]);
    }

    #[test]
    fn problems_dont_mention_the_terminal() {
        let pc = Pc::new("problems");
        let error = Error::new(Kind::AppRunning, "It's still running.", "Close it, or use --force.");
        let page = failed(&pc.package(V1).header, &Origin::of(&pc.vlyget, &pc.package(V1)), &error);
        assert!(!says(&page, "--") && says(&page, "Close Dummy app yourself"));
    }
}
