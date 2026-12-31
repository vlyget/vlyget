//! Everything that takes a while happens on this thread, one thing after the other. The window only hears about it.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use vlyget_core::install::{Installed, Options};
use vlyget_core::online::Download;
use vlyget_core::{Error, Event, Kind, Observer, Package, Result, VlyGet};

/// The package that the window is about. Only the worker reads its files.
pub enum Subject {
    File(Package),
    /// Deleted when the window is done with it.
    Download(Download),
}

impl Subject {
    pub fn package(&self) -> &Package {
        match self {
            Subject::File(package) => package,
            Subject::Download(download) => &download.package,
        }
    }

    /// The pictures of the package. A damaged one is just missing here, and `Job::Check` finds out why.
    pub fn picture(&self, path: &Option<String>) -> Option<Vec<u8>> {
        path.as_ref().and_then(|path| self.package().read_file(path).ok())
    }
}

pub enum Job {
    /// Whether every file in the package is good. The window is already open by then.
    Check,
    Install(Options),
    /// The newest version.
    Get,
}

pub enum News {
    Damaged,
    Step(String),
    /// In percent.
    Progress(u32),
    Installed(Installed, Vec<String>),
    Got(Box<Subject>),
    Failed(Error),
}

pub struct Worker {
    jobs: Sender<(Arc<Subject>, Job)>,
    pub news: Receiver<News>,
    is_cancelled: Arc<AtomicBool>,
}

struct Watch<'a> {
    tell: &'a dyn Fn(News),
    is_cancelled: &'a AtomicBool,
    percent: u32,
    warnings: Vec<String>,
}

impl Observer for Watch<'_> {
    fn event(&mut self, event: Event) {
        match event {
            Event::Step(text) => {
                self.percent = 0;
                (self.tell)(News::Step(text));
            }
            Event::Progress { done, total } => {
                let percent = (done * 100 / total.max(1)) as u32;
                if percent != self.percent {
                    self.percent = percent;
                    (self.tell)(News::Progress(percent));
                }
            }
            Event::Warning(text) => self.warnings.push(text),
        }
    }
    fn carry_on(&mut self) -> bool {
        !self.is_cancelled.load(Ordering::Relaxed)
    }
}

impl Worker {
    /// `wake` is called after each piece of news.
    pub fn start(vlyget: VlyGet, wake: impl Fn() + Send + 'static) -> Self {
        let (jobs, todo) = channel::<(Arc<Subject>, Job)>();
        let (told, news) = channel();
        let is_cancelled = Arc::new(AtomicBool::new(false));
        let cancel = is_cancelled.clone();
        std::thread::spawn(move || {
            let tell = |news| {
                let _ = told.send(news);
                wake();
            };
            for (subject, job) in todo {
                let mut watch = Watch { tell: &tell, is_cancelled: &cancel, percent: 0, warnings: Vec::new() };
                let package = subject.package();
                match job {
                    Job::Check => {
                        if package.check().is_err() {
                            tell(News::Damaged);
                        }
                    }
                    Job::Install(options) => tell(match vlyget.install(package, options, &mut watch) {
                        Ok(installed) => News::Installed(installed, watch.warnings),
                        Err(error) if error.kind == Kind::Damaged => News::Damaged,
                        Err(error) => News::Failed(error),
                    }),
                    Job::Get => {
                        let got = get(&vlyget, package, &mut watch);
                        tell(
                            got.map_or_else(News::Failed, |download| News::Got(Box::new(Subject::Download(download)))),
                        );
                    }
                }
            }
        });
        Self { jobs, news, is_cancelled }
    }

    pub fn give(&self, subject: &Arc<Subject>, job: Job) {
        self.is_cancelled.store(false, Ordering::Relaxed);
        let _ = self.jobs.send((subject.clone(), job));
    }

    /// Undoes what's happening. If it's too late for that, it completes.
    pub fn cancel(&self) {
        self.is_cancelled.store(true, Ordering::Relaxed);
    }
}

/// The newest version by now, which can be newer than the one that was offered.
fn get(vlyget: &VlyGet, package: &Package, observer: &mut dyn Observer) -> Result<Download> {
    let header = &package.header;
    let recorded = vlyget.status(&header.id).ok().and_then(|status| status.app.active.source);
    let repo = vlyget.source(&header.id, package.source.as_ref().or(recorded.as_ref())).ok_or_else(|| {
        let what = format!("VlyGet doesn't know where other versions of {} are.", header.name);
        Error::new(Kind::NotFound, what, "Look on its homepage.")
    })?;
    vlyget.catalog_if_possible(observer)?;
    let releases = vlyget.releases(&repo, observer)?;
    let download = vlyget.download(&repo, vlyget.choose(&repo, &releases, None)?, observer)?;
    // It's only shown if it can be installed.
    download.package.check_while(&mut || observer.carry_on())?;
    Ok(download)
}
