//! The website: plain pages from the signed catalog, without scripts or anything from elsewhere.

use crate::catalog::{icon_path, read_signed};
use std::path::Path;
use vlyget_core::catalog::{Catalog, Listed, Release};
use vlyget_core::places::{INSTALLER_URL, OWN_ID};
use vlyget_core::{Error, Kind, Result};

/// Shows that a folder is one of these, and can be made again.
const MARK: &str = ".vlyget-site";
/// Even if something got past the escaping, a browser wouldn't run it or load it.
const POLICY: &str = "default-src 'none'; style-src 'self'; img-src 'self'; base-uri 'none'; form-action 'none'";

pub fn make(folder: &Path, out: &Path) -> Result<()> {
    let catalog = read_signed(folder)?;
    let is_empty = !out.exists() || std::fs::read_dir(out).is_ok_and(|mut entries| entries.next().is_none());
    if !is_empty && !out.join(MARK).exists() {
        let what = format!("{} has something else in it.", out.display());
        return Err(Error::new(Kind::Conflict, what, "Choose a new folder with --out."));
    }
    let write = || {
        std::fs::create_dir_all(out)?;
        std::fs::write(out.join(MARK), "Made by vlyget-publish. Everything in apps is made again each time.\n")?;
        // Pages of apps that are gone shouldn't stay.
        match std::fs::remove_dir_all(out.join("apps")) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        std::fs::create_dir_all(out.join("apps"))?;
        std::fs::write(out.join("style.css"), include_str!("site.css"))?;
        std::fs::write(out.join("index.html"), index(&catalog, folder))?;
        for app in &catalog.apps {
            let icon = icon_path(folder, &app.id);
            if icon.exists() {
                std::fs::copy(icon, out.join("apps").join(format!("{}.png", app.id)))?;
            }
            std::fs::write(out.join("apps").join(format!("{}.html", app.id)), page(app, folder))?;
        }
        Ok(())
    };
    write()
        .map_err(|error: std::io::Error| Error::failed(format!("Could not make the website: {error}"), "Try again."))?;
    println!("Made {} pages in {}, from catalog number {}.", catalog.apps.len() + 1, out.display(), catalog.serial);
    println!("Upload everything in there to where the website is.");
    Ok(())
}

/// All text from packages goes through this.
fn escape(text: &str) -> String {
    let mut safe = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => safe.push_str("&amp;"),
            '<' => safe.push_str("&lt;"),
            '>' => safe.push_str("&gt;"),
            '"' => safe.push_str("&quot;"),
            '\'' => safe.push_str("&#39;"),
            c => safe.push(c),
        }
    }
    safe
}

/// `root` is how to get from this page to the start.
fn layout(title: &str, description: &str, root: &str, content: &str) -> String {
    format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta http-equiv=\"Content-Security-Policy\" content=\"{POLICY}\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <meta name=\"referrer\" content=\"no-referrer\">\n\
         <meta name=\"description\" content=\"{}\">\n<title>{}</title>\n\
         <link rel=\"stylesheet\" href=\"{root}style.css\">\n</head>\n<body>\n{content}</body>\n</html>\n",
        escape(description),
        escape(title),
    )
}

fn icon(app: &Listed, folder: &Path, root: &str) -> String {
    if icon_path(folder, &app.id).exists() {
        format!("<img class=\"icon\" src=\"{root}apps/{}.png\" alt=\"\">", app.id)
    } else {
        let letter = app.name.chars().next().unwrap_or('?').to_uppercase().to_string();
        format!("<span class=\"icon letter\" aria-hidden=\"true\">{}</span>", escape(&letter))
    }
}

fn index(catalog: &Catalog, folder: &Path) -> String {
    let mut apps: Vec<&Listed> = catalog.apps.iter().collect();
    apps.sort_by_key(|app| app.name.to_lowercase());
    let items: String = apps
        .iter()
        .map(|app| {
            let latest = match app.latest {
                Some(latest) => format!("<span class=\"soft\">{latest}</span>"),
                None => "<span class=\"warn\">Withdrawn</span>".into(),
            };
            format!(
                "<li><a href=\"apps/{}.html\">{}<span class=\"about\"><strong>{}</strong>{}</span>{latest}</a></li>\n",
                app.id,
                icon(app, folder, ""),
                escape(&app.name),
                escape(&app.description),
            )
        })
        .collect();
    let content = format!(
        "<header>\n<h1>Apps by vlyth</h1>\n<p class=\"soft\">For Windows, installed and updated with VlyGet.</p>\n</header>\n\
         <main>\n<ul class=\"apps\">\n{items}</ul>\n</main>\n\
         <footer>From catalog number {}, {}.</footer>\n",
        catalog.serial,
        catalog.created.day(),
    );
    layout("Apps by vlyth", "Windows apps by vlyth, installed and updated with VlyGet.", "", &content)
}

/// For someone without VlyGet. The names of apps after it are installed as well, which `| iex` can't do.
fn first_command(app: &Listed) -> String {
    if app.id == OWN_ID {
        format!("irm {INSTALLER_URL} | iex")
    } else {
        format!("& ([scriptblock]::Create((irm {INSTALLER_URL}))) {}", app.id)
    }
}

/// Every way to get it.
fn install(app: &Listed, release: &Release) -> String {
    let name = escape(&app.name);
    let command = |text: &str, command: &str| format!("<p>{text}</p>\n<pre><code>{}</code></pre>\n", escape(command));
    let title = "<h2>Install</h2>\n";
    if app.id == OWN_ID {
        let first = command("Open PowerShell and run this:", &first_command(app));
        return format!("{title}{first}{}", command("If you already have it:", "vlyget self-update"));
    }
    let known = command("If you have VlyGet, in a terminal:", &format!("vlyget install {}", app.id));
    let text = format!("If you don't, open PowerShell and run this. It installs VlyGet, and then {name}:");
    let new = command(&text, &first_command(app));
    let link = |url: &str, what: &str, size: u64, note: &str| {
        let version = release.version;
        format!("<li><a href=\"{}\">{name} {version} as {what}</a> ({}). {note}</li>\n", escape(url), crate::size(size))
    };
    let note = "Double-click it if you have VlyGet, also without internet.";
    let mut links = link(&release.url, "a .vly package", release.size, note);
    if let Some(exe) = &release.exe {
        let note = "It runs without being installed, and VlyGet doesn't update it.";
        links.push_str(&link(&exe.url, "an .exe", exe.size, note));
    }
    format!("{title}{known}{new}<p>Or download it:</p>\n<ul>\n{links}</ul>\n")
}

fn page(app: &Listed, folder: &Path) -> String {
    let name = escape(&app.name);
    let mut content = format!(
        "<header>\n<a href=\"../index.html\">All apps</a>\n<div class=\"top\">{}<div><h1>{name}</h1>\n\
         <p class=\"soft\">{}</p></div></div>\n</header>\n<main>\n",
        icon(app, folder, "../"),
        escape(&app.description),
    );
    match app.latest.and_then(|latest| app.release(latest)) {
        Some(release) => {
            content.push_str(&install(app, release));
            content.push_str(&format!(
                "<h2>This version</h2>\n<dl>\n<dt>Version</dt><dd>{}</dd>\n<dt>Released</dt><dd>{}</dd>\n\
                 <dt>SHA-256</dt><dd class=\"hash\"><code>{}</code> (.vly)</dd>\n",
                release.version, release.released, release.sha256,
            ));
            if let Some(exe) = &release.exe {
                content.push_str(&format!("<dt></dt><dd class=\"hash\"><code>{}</code> (.exe)</dd>\n", exe.sha256));
            }
        }
        None => {
            content.push_str("<p class=\"warn\">Every version was withdrawn, so it can't be installed now.</p>\n<dl>\n")
        }
    }
    content.push_str(&format!(
        "<dt>License</dt><dd>{}</dd>\n<dt>Homepage</dt><dd><a href=\"{}\">{}</a></dd>\n</dl>\n",
        escape(&app.license),
        escape(&app.homepage),
        escape(app.homepage.trim_start_matches("https://")),
    ));
    if !app.changes.is_empty() {
        let items: String = app.changes.iter().map(|change| format!("<li>{}</li>\n", escape(change))).collect();
        content.push_str(&format!(
            "<h2>What it changes</h2>\n<p class=\"soft\">In the developer's words. VlyGet doesn't check this.</p>\n<ul>\n{items}</ul>\n"
        ));
    }
    let rows: String = app
        .versions
        .iter()
        .map(|release| {
            let state = match &release.withdrawn {
                Some(reason) => format!("<span class=\"warn\">Withdrawn:</span> {}", escape(reason)),
                None => format!("<a href=\"{}\">Download</a>", escape(&release.url)),
            };
            format!("<tr><td>{}</td><td>{}</td><td>{state}</td></tr>\n", release.version, release.released)
        })
        .collect();
    content.push_str(&format!(
        "<h2>All versions</h2>\n<div class=\"scroll\"><table>\n<tr><th>Version</th><th>Released</th><th>File</th></tr>\n{rows}</table></div>\n</main>\n\
         <footer>VlyGet checks that a package was signed by vlyth. That isn't Windows code signing, so Windows may still warn about an app.</footer>\n"
    ));
    layout(&format!("{} for Windows", app.name), &app.description, "../", &content)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_from_packages_stays_text() {
        let evil = "<script>alert(1)</script>\"'&";
        let mut app: Listed = serde_json::from_value(serde_json::json!({
            "id": "app", "name": evil, "description": evil, "homepage": "https://example.com/?a=1&b=2", "license": evil,
            "changes": [evil], "latest": "1.0.0", "versions": [
                { "version": "2.0.0", "url": "https://example.com/2.vly", "size": 1, "sha256": "ab", "released": "2027-01-01", "withdrawn": evil },
                { "version": "1.0.0", "url": "https://example.com/1.vly", "size": 1, "sha256": "ab", "released": "2027-01-01" },
            ],
        }))
        .unwrap();
        for latest in [app.latest, None] {
            app.latest = latest;
            let catalog = Catalog {
                schema: 1,
                serial: 1,
                created: vlyget_core::time::Time(0),
                expires: vlyget_core::time::Time(1),
                apps: vec![app.clone()],
            };
            for html in [page(&app, Path::new("none")), index(&catalog, Path::new("none"))] {
                assert!(
                    !html.contains("<script") && !html.contains("\"'&\"") && html.contains("&lt;script&gt;"),
                    "{html}"
                );
            }
        }
        assert_eq!(escape(evil), "&lt;script&gt;alert(1)&lt;/script&gt;&quot;&#39;&amp;");
    }
}
