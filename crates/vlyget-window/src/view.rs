//! The window, made of Windows' own text and buttons, so that the keyboard and screen readers work.
//!
//! It's a dialog with a part that can scroll, and the buttons below it. Every change of page makes them again.

use crate::color::{Rgb, Theme, mix, shade, text_on};
use crate::page::{self, Action, Block, Button, Page};
use crate::picture::Picture;
use crate::worker::{Job, News, Subject, Worker};
use std::cell::{Cell, RefCell};
use std::path::Path;
use std::sync::Arc;
use vlyget_core::header::accent_color;
use vlyget_core::windows::process;
use vlyget_core::{Error, Kind, VlyGet};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, PCWSTR, Result, w};

/// All sizes are for a screen at 100%.
const WIDTH: i32 = 420;
const TALLEST: i32 = 640;
const MARGIN: i32 = 20;
const FOOTER: i32 = 61;
const ICON: i32 = 56;
const BANNER: i32 = 140;
const BUTTON: (i32, i32) = (92, 32);

/// The worker has news.
const WM_NEWS: u32 = WM_APP + 1;
/// Something changed while the page was being made, so it has to be made again.
const WM_BUILD: u32 = WM_APP + 2;
/// The first button. The others follow.
const FIRST_BUTTON: usize = 100;
// For text: & is an ordinary letter, and it wraps in the same way as when it's measured.
const SS_NOPREFIX: u32 = 0x80;
const SS_EDITCONTROL: u32 = 0x2000;
const SCROLLING: PCWSTR = w!("VlyGetPage");

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Shows what could be done.
    Ready,
    Working,
    /// Shows how it went.
    Over,
}

/// Never borrowed while Windows is asked to do something, because that can call back into here.
struct App {
    vlyget: VlyGet,
    subject: Option<Arc<Subject>>,
    icon: Option<Vec<u8>>,
    banner: Option<Vec<u8>>,
    file: String,
    page: Page,
    mode: Mode,
    worker: Worker,
    /// Close as soon as what's happening has been undone.
    is_closing: bool,
    is_shown: bool,
}

/// What the painting needs.
struct Paint {
    theme: Theme,
    dpi: i32,
    marks: Vec<Mark>,
    /// Text that isn't in the usual colour, or on something else than the page.
    text: Vec<(isize, Rgb, Rgb)>,
    fonts: Vec<HFONT>,
    page: HBRUSH,
    footer: HBRUSH,
    note: HBRUSH,
    scrolled: i32,
    height: i32,
    shown: i32,
    buttons: Vec<Button>,
    is_plain: bool,
    content: HWND,
}

/// What's painted between the texts.
enum Mark {
    Bullet(i32, i32),
    Note(RECT),
    Picture(Picture, i32, i32, i32),
    Warning(RECT),
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static IS_BUILDING: Cell<bool> = const { Cell::new(false) };
    static PAINT: RefCell<Option<Paint>> = const { RefCell::new(None) };
}

fn app<T>(action: impl FnOnce(&mut App) -> T) -> Option<T> {
    APP.with_borrow_mut(|app| app.as_mut().map(action))
}

fn paint<T>(action: impl FnOnce(&mut Paint) -> T) -> Option<T> {
    PAINT.with_borrow_mut(|paint| paint.as_mut().map(action))
}

pub fn run(vlyget: VlyGet, path: &Path) -> Result<()> {
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let controls = INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_PROGRESS_CLASS | ICC_STANDARD_CLASSES,
        };
        let _ = InitCommonControlsEx(&controls);
        let instance = GetModuleHandleW(None)?.into();
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(scrolling),
            hInstance: instance,
            lpszClassName: SCROLLING,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        });
        // An empty dialog. As an ordinary one, screen readers read all of its text when it opens.
        #[repr(C, align(4))]
        struct Template(DLGTEMPLATE, [u16; 3]);
        let style = WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
        let template = Template(DLGTEMPLATE { style: style.0, ..Default::default() }, [0; 3]);
        let window = CreateDialogIndirectParamW(Some(instance), &template.0, None, Some(dialog), LPARAM(0))?;
        SetWindowTextW(window, w!("VlyGet"))?;
        for (size, metric) in [(ICON_BIG, SM_CXICON), (ICON_SMALL, SM_CXSMICON)] {
            let pixels = GetSystemMetricsForDpi(metric, dpi_of(window));
            let id = PCWSTR(std::ptr::without_provenance(1));
            if let Ok(icon) = LoadImageW(Some(instance), id, IMAGE_ICON, pixels, pixels, LR_SHARED) {
                SendMessageW(window, WM_SETICON, Some(WPARAM(size as usize)), Some(LPARAM(icon.0 as isize)));
            }
        }

        let address = window.0 as isize;
        let worker = Worker::start(vlyget.clone(), move || {
            let _ = PostMessageW(Some(HWND(address as *mut _)), WM_NEWS, WPARAM(0), LPARAM(0));
        });
        let file = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned();
        let opened = vlyget.open(path);
        APP.set(Some(App {
            vlyget,
            subject: None,
            icon: None,
            banner: None,
            page: Page::default(),
            mode: Mode::Over,
            worker,
            is_closing: false,
            is_shown: false,
            file,
        }));
        match opened {
            Ok(package) => take(window, Subject::File(package)),
            Err(error) => refuse(window, |file| page::refused(file, &error)),
        }
        let _ = ShowWindow(window, SW_SHOW);
        let _ = SetForegroundWindow(window);
        app(|app| app.is_shown = true);
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            if message.message == WM_KEYDOWN && scroll_with_key(message.wParam.0 as u16) {
                continue;
            }
            if !IsDialogMessageW(window, &message).as_bool() {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        // Deletes a download, and lets go of the file.
        APP.set(None);
    }
    Ok(())
}

/// Shows a good package.
fn take(window: HWND, subject: Subject) {
    let header = &subject.package().header;
    let (icon, banner) = (subject.picture(&header.look.icon), subject.picture(&header.look.banner));
    app(|app| {
        app.subject = Some(Arc::new(subject));
        app.icon = icon;
        app.banner = banner;
    });
    look_again(window);
    // The window is there already while this happens.
    app(|app| {
        if let Some(subject) = &app.subject {
            app.worker.give(subject, Job::Check);
        }
    });
}

fn package_page() -> Option<Page> {
    app(|app| {
        let package = app.subject.as_ref()?.package();
        Some(page::for_package(&app.vlyget, package))
    })?
}

/// What can be done now. Something may have changed since the last time.
fn look_again(window: HWND) {
    if let Some(page) = package_page() {
        show(window, page, Mode::Ready);
    }
}

fn refuse(window: HWND, page: impl FnOnce(&str) -> Page) {
    let page = app(|app| {
        // It's damaged, so nothing of it stays on the screen.
        app.subject = None;
        app.icon = None;
        app.banner = None;
        page(&app.file)
    });
    if let Some(page) = page {
        show(window, page, Mode::Over);
    }
}

fn show(window: HWND, page: Page, mode: Mode) {
    let summary = page.blocks.iter().find_map(|block| match block {
        Block::Text(text) => Some(text.clone()),
        Block::Note { lead, text } => Some(format!("{lead}. {text}")),
        _ => None,
    });
    let is_shown = app(|app| {
        app.page = page;
        app.mode = mode;
        app.is_shown
    });
    build(window);
    // The first page is read as a dialog. After that, screen readers have to be told.
    if let (Some(true), Some(summary)) = (is_shown, summary) {
        announce(window, &summary);
    }
}

fn announce(window: HWND, text: &str) {
    unsafe {
        let mut provider = None;
        if UiaClientsAreListening().as_bool() {
            provider = UiaHostProviderFromHwnd(window).ok();
        }
        if let Some(provider) = provider {
            let (kind, how) = (NotificationKind_ActionCompleted, NotificationProcessing_ImportantMostRecent);
            let _ = UiaRaiseNotificationEvent(&provider, kind, how, &text.into(), &"VlyGetPage".into());
        }
    }
}

fn act(window: HWND, action: Action) {
    let working = |step: &str| {
        app(|app| {
            let package = app.subject.as_ref()?.package();
            Some(page::working(&package.header, &page::Origin::of(&app.vlyget, package), step))
        })?
    };
    let give = |job: Job| {
        app(|app| {
            if let Some(subject) = &app.subject {
                app.worker.give(subject, job);
            }
        })
    };
    match action {
        Action::Close => close(window),
        Action::Cancel => cancel(window),
        Action::Again => look_again(window),
        Action::Install(options) => {
            if let Some(page) = working("Checking the package") {
                show(window, page, Mode::Working);
                give(Job::Install(options));
            }
        }
        Action::Get(version) => {
            if let Some(page) = working(&format!("Getting version {version}")) {
                show(window, page, Mode::Working);
                give(Job::Get);
            }
        }
        Action::Settings => unsafe {
            ShellExecuteW(Some(window), w!("open"), w!("ms-settings:appsfeatures"), None, None, SW_SHOWNORMAL);
        },
        Action::Open => {
            let result = app(|app| {
                let id = &app.subject.as_ref()?.package().header.id;
                let status = app.vlyget.status(id).ok()?;
                let program = app.vlyget.places.current(id).join(status.app.active.header.run.replace('/', "\\"));
                unsafe {
                    let _ = AllowSetForegroundWindow(ASFW_ANY); // it's the one that was clicked for
                }
                Some(process::start(&program, &[]))
            });
            match result.flatten() {
                Some(Err(error)) => fail(window, &Error::failed(format!("Windows didn't start it: {error}"), "")),
                _ => close(window),
            }
        }
    }
}

fn cancel(window: HWND) {
    app(|app| app.worker.cancel());
    unsafe {
        if let Ok(button) = GetDlgItem(Some(window), FIRST_BUTTON as i32) {
            let _ = EnableWindow(button, false);
        }
    }
    set_step(window, "Undoing what was done so far");
}

fn close(window: HWND) {
    if app(|app| app.mode) == Some(Mode::Working) {
        app(|app| app.is_closing = true);
        cancel(window);
    } else {
        let _ = unsafe { DestroyWindow(window) };
    }
}

fn fail(window: HWND, error: &Error) {
    let page = app(|app| {
        let package = app.subject.as_ref()?.package();
        Some(page::failed(&package.header, &page::Origin::of(&app.vlyget, package), error))
    });
    if let Some(page) = page.flatten() {
        show(window, page, Mode::Over);
    }
}

fn hear(window: HWND, news: News) {
    match news {
        News::Damaged => {
            // If it was already being installed, that found the same and undid everything.
            if app(|app| app.subject.is_some()) == Some(true) {
                refuse(window, page::damaged);
            }
        }
        News::Step(step) => set_step(window, &step),
        News::Progress(percent) => set_progress(window, Some(percent)),
        News::Installed(installed, warnings) => {
            app(|app| app.is_closing = false); // too late, and worth knowing
            let page = app(|app| {
                let package = app.subject.as_ref()?.package();
                Some(page::done(
                    &package.header,
                    &page::Origin::of(&app.vlyget, package),
                    installed.reopened,
                    &warnings,
                ))
            });
            if let Some(page) = page.flatten() {
                show(window, page, Mode::Over);
            }
        }
        News::Got(subject) => take(window, *subject),
        News::Failed(error) => {
            if app(|app| app.is_closing) == Some(true) {
                app(|app| app.mode = Mode::Over);
                close(window);
            } else if error.kind == Kind::Cancelled {
                look_again(window);
            } else {
                fail(window, &error);
            }
        }
    }
}

fn set_step(window: HWND, step: &str) {
    if app(|app| app.mode) == Some(Mode::Working) {
        unsafe {
            if let Ok(text) = GetDlgItem(content_of(window), STEP) {
                let _ = SetWindowTextW(text, &HSTRING::from(step));
            }
        }
        set_progress(window, None);
    }
}

/// Without a percentage it only shows that something is happening.
fn set_progress(window: HWND, percent: Option<u32>) {
    unsafe {
        let Ok(bar) = GetDlgItem(content_of(window), PROGRESS) else { return };
        let style = GetWindowLongPtrW(bar, GWL_STYLE);
        let moving = PBS_MARQUEE as isize;
        let new = if percent.is_some() { style & !moving } else { style | moving };
        if new != style {
            SetWindowLongPtrW(bar, GWL_STYLE, new);
            SendMessageW(bar, PBM_SETMARQUEE, Some(WPARAM(percent.is_none() as usize)), Some(LPARAM(30)));
        }
        if let Some(percent) = percent {
            SendMessageW(bar, PBM_SETPOS, Some(WPARAM(percent as usize)), None);
        }
    }
}

fn content_of(_: HWND) -> Option<HWND> {
    paint(|paint| paint.content)
}

const STEP: i32 = 50;
const PROGRESS: i32 = 51;

// Making the page.

fn dpi_of(window: HWND) -> u32 {
    if vlyget_core::places::IS_FOR_TESTS
        && let Some(dpi) = std::env::var("VLYGET_TEST_DPI").ok().and_then(|dpi| dpi.parse().ok())
    {
        return dpi;
    }
    unsafe { GetDpiForWindow(window) }
}

fn is_dark() -> bool {
    if vlyget_core::places::IS_FOR_TESTS
        && let Ok(theme) = std::env::var("VLYGET_TEST_THEME")
    {
        return theme == "dark";
    }
    let (mut light, mut size) = (1u32, 4u32);
    let key = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
    let into = Some((&raw mut light).cast());
    let result = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, key, w!("AppsUseLightTheme"), RRF_RT_REG_DWORD, None, into, Some(&mut size))
    };
    result.is_ok() && light == 0
}

/// Someone who needs a contrast theme gets exactly those colours. None if it's off.
fn contrast_theme() -> Option<Theme> {
    let mut info = HIGHCONTRASTW { cbSize: size_of::<HIGHCONTRASTW>() as u32, ..Default::default() };
    let into = Some((&raw mut info).cast());
    let asked = unsafe { SystemParametersInfoW(SPI_GETHIGHCONTRAST, info.cbSize, into, Default::default()) };
    if asked.is_err() || !info.dwFlags.contains(HCF_HIGHCONTRASTON) {
        return None;
    }
    let color = |index| {
        let [r, g, b, _] = unsafe { GetSysColor(index) }.to_le_bytes();
        [r, g, b]
    };
    let (page, text) = (color(COLOR_WINDOW), color(COLOR_WINDOWTEXT));
    Some(Theme {
        is_dark: false,
        page,
        footer: page,
        line: text,
        text,
        soft: text,
        good: text,
        bad: text,
        note: page,
        note_lead: text,
        button: page,
        main: color(COLOR_HIGHLIGHT),
        on_main: color(COLOR_HIGHLIGHTTEXT),
    })
}

fn color(color: Rgb) -> COLORREF {
    COLORREF(u32::from_le_bytes([color[0], color[1], color[2], 0]))
}

impl Paint {
    fn new(window: HWND, theme: Theme, is_plain: bool, buttons: Vec<Button>) -> Self {
        let dpi = dpi_of(window) as i32;
        let font = |size: i32, name: PCWSTR| unsafe {
            let height = -(size * dpi + 48) / 96;
            let quality = CLEARTYPE_QUALITY;
            let (charset, out, clip) = (DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS);
            CreateFontW(height, 0, 0, 0, FW_NORMAL.0 as i32, 0, 0, 0, charset, out, clip, quality, 0, name)
        };
        let (normal, strong) = (w!("Segoe UI"), w!("Segoe UI Semibold"));
        unsafe {
            Self {
                theme,
                dpi,
                marks: Vec::new(),
                text: Vec::new(),
                fonts: vec![
                    font(14, normal),
                    font(13, normal),
                    font(14, strong),
                    font(20, strong),
                    font(13, strong),
                    font(30, strong),
                ],
                page: CreateSolidBrush(color(theme.page)),
                footer: CreateSolidBrush(color(theme.footer)),
                note: CreateSolidBrush(color(theme.note)),
                scrolled: 0,
                height: 0,
                shown: 0,
                buttons,
                is_plain,
                content: HWND::default(),
            }
        }
    }
}

impl Drop for Paint {
    fn drop(&mut self) {
        unsafe {
            for font in &self.fonts {
                let _ = DeleteObject((*font).into());
            }
            for brush in [self.page, self.footer, self.note] {
                let _ = DeleteObject(brush.into());
            }
        }
    }
}

#[derive(Clone, Copy)]
enum Font {
    Text,
    Small,
    Strong,
    Title,
    SmallStrong,
    Sign,
}

/// Puts texts below each other.
struct Layout {
    content: HWND,
    theme: Theme,
    dpi: i32,
    fonts: Vec<HFONT>,
    y: i32,
    marks: Vec<Mark>,
    text: Vec<(isize, Rgb, Rgb)>,
}

impl Layout {
    fn px(&self, size: i32) -> i32 {
        (size * self.dpi + 48) / 96
    }

    /// How large it is if it can be `width` wide. Text with a longer word than that is wrapped in the middle of it.
    fn measure(&self, text: &HSTRING, font: Font, width: i32) -> SIZE {
        unsafe {
            let screen = GetDC(None);
            let old = SelectObject(screen, self.fonts[font as usize].into());
            let mut area = RECT { right: width, ..Default::default() };
            let flags = DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX | DT_EDITCONTROL;
            DrawTextW(screen, &mut text.to_vec(), &mut area, flags);
            SelectObject(screen, old);
            ReleaseDC(None, screen);
            SIZE { cx: area.right, cy: area.bottom }
        }
    }

    /// Adds text at `x`, and moves down.
    fn add(&mut self, text: &str, font: Font, x: i32, width: i32, color: Rgb, behind: Rgb) -> Result<HWND> {
        let text = HSTRING::from(text);
        let height = self.measure(&text, font, width).cy;
        unsafe {
            let style = WS_CHILD | WS_VISIBLE | WINDOW_STYLE(SS_NOPREFIX | SS_EDITCONTROL);
            let (parent, y) = (Some(self.content), self.y);
            let label = CreateWindowExW(
                Default::default(),
                w!("STATIC"),
                &text,
                style,
                x,
                y,
                width,
                height,
                parent,
                None,
                None,
                None,
            )?;
            SendMessageW(label, WM_SETFONT, Some(WPARAM(self.fonts[font as usize].0 as usize)), None);
            self.text.push((label.0 as isize, color, behind));
            self.y += height;
            Ok(label)
        }
    }
}

fn build(window: HWND) {
    // Moving the window to a screen with another scale asks for a new page while this one isn't done.
    if IS_BUILDING.replace(true) {
        let _ = unsafe { PostMessageW(Some(window), WM_BUILD, WPARAM(0), LPARAM(0)) };
        return;
    }
    let result = try_build(window);
    IS_BUILDING.set(false);
    if let Err(error) = result {
        // Without a page there's nothing to press, so this can only end.
        let text = HSTRING::from(format!("The window can't be shown: {}", error.message()));
        unsafe {
            MessageBoxW(Some(window), &text, w!("VlyGet"), MB_ICONERROR);
            let _ = DestroyWindow(window);
        }
    }
}

fn try_build(window: HWND) -> Result<()> {
    let Some((page, accent, icon, banner)) = app(|app| {
        let look = app.subject.as_ref().map(|subject| subject.package().header.look.clone()).unwrap_or_default();
        let accent = look.accent.as_deref().and_then(accent_color);
        (app.page.clone(), accent, app.icon.clone(), app.banner.clone())
    }) else {
        return Ok(());
    };
    let plain = contrast_theme();
    let theme = plain.unwrap_or_else(|| Theme::new(is_dark(), accent));
    let new = Paint::new(window, theme, plain.is_some(), page.buttons.clone());
    let (dpi, fonts) = (new.dpi, new.fonts.clone());
    unsafe {
        SendMessageW(window, WM_SETREDRAW, Some(WPARAM(0)), None);
        while let Ok(child) = GetWindow(window, GW_CHILD) {
            DestroyWindow(child)?;
        }
        // Only now, because the old texts used the old fonts.
        PAINT.set(Some(new));
        frame(window, &theme);
        let style = WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN;
        let content =
            CreateWindowExW(WS_EX_CONTROLPARENT, SCROLLING, None, style, 0, 0, 10, 10, Some(window), None, None, None)?;
        paint(|paint| paint.content = content);

        let mut layout = Layout { content, theme, dpi, fonts, y: 0, marks: Vec::new(), text: Vec::new() };
        fill(&mut layout, &page, icon.as_deref(), banner.as_deref())?;
        let height = layout.y + layout.px(18);
        let (width, footer) = (layout.px(WIDTH), layout.px(FOOTER));
        let area = work_area(window);
        let mut outer = RECT { right: width, ..Default::default() };
        let style = WINDOW_STYLE(GetWindowLongPtrW(window, GWL_STYLE) as u32);
        AdjustWindowRectExForDpi(&mut outer, style, false, Default::default(), dpi as u32)?;
        let edge = outer.bottom - outer.top;
        let most = layout.px(TALLEST).min(area.bottom - area.top - edge - layout.px(16));
        let shown = height.min(most - footer);
        paint(|paint| {
            paint.marks = std::mem::take(&mut layout.marks);
            paint.text = std::mem::take(&mut layout.text);
            paint.height = height;
            paint.shown = shown;
        });

        place(window, outer.right - outer.left, shown + footer + edge, area)?;
        MoveWindow(content, 0, 0, width, shown, false)?;
        if height > shown {
            let style = GetWindowLongPtrW(content, GWL_STYLE);
            SetWindowLongPtrW(content, GWL_STYLE, style | WS_VSCROLL.0 as isize);
            let _ = SetWindowTheme(content, if theme.is_dark { w!("DarkMode_Explorer") } else { w!("Explorer") }, None);
            let info = SCROLLINFO {
                cbSize: size_of::<SCROLLINFO>() as u32,
                fMask: SIF_RANGE | SIF_PAGE | SIF_POS,
                nMax: height - 1,
                nPage: shown as u32,
                ..Default::default()
            };
            SetScrollInfo(content, SB_VERT, &info, false);
            SetWindowPos(content, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER)?;
        }
        add_buttons(window, &layout, &page, width, shown)?;
        SendMessageW(window, WM_SETREDRAW, Some(WPARAM(1)), None);
        let _ = RedrawWindow(Some(window), None, None, RDW_ERASE | RDW_FRAME | RDW_INVALIDATE | RDW_ALLCHILDREN);
    }
    Ok(())
}

fn fill(layout: &mut Layout, page: &Page, icon: Option<&[u8]>, banner: Option<&[u8]>) -> Result<()> {
    let theme = layout.theme;
    let (margin, icon_size) = (layout.px(MARGIN), layout.px(ICON));
    let full = layout.px(WIDTH) - margin * 2;
    if let Some(banner) = banner.and_then(|banner| Picture::new(banner, layout.px(WIDTH)).ok()) {
        let height = banner.shown_height(layout.px(BANNER));
        layout.marks.push(Mark::Picture(banner, 0, 0, height));
        layout.y = height;
    }

    let top = layout.y + layout.px(16);
    let mut x = margin;
    if page.is_bad {
        let area = RECT { left: margin, top, right: margin + icon_size, bottom: top + icon_size };
        layout.marks.push(Mark::Warning(area));
        x += icon_size + layout.px(14);
    } else if let Some(icon) = icon.and_then(|icon| Picture::new(icon, icon_size).ok()) {
        layout.marks.push(Mark::Picture(icon, margin, top, icon_size));
        x += icon_size + layout.px(14);
    }
    let width = layout.px(WIDTH) - margin - x;
    layout.y = top;
    layout.add(&page.title, Font::Title, x, width, theme.text, theme.page)?;
    layout.add(&page.subtitle, Font::Small, x, width, theme.soft, theme.page)?;
    if let Some(origin) = &page.origin {
        let color = if origin.is_approved { theme.good } else { theme.soft };
        layout.add(&origin.text, Font::SmallStrong, x, width, color, theme.page)?;
    }
    layout.y = layout.y.max(top + icon_size);

    for block in &page.blocks {
        match block {
            Block::Text(text) => {
                layout.y += layout.px(12);
                let label = layout.add(text, Font::Text, margin, full, theme.text, theme.page)?;
                if page.has_progress {
                    // The next step may need more room than this one, and screen readers find it by its number.
                    unsafe {
                        SetWindowLongPtrW(label, GWLP_ID, STEP as isize);
                        let two = layout.measure(&"x\nx".into(), Font::Text, full).cy;
                        SetWindowPos(label, None, 0, 0, full, two, SWP_NOMOVE | SWP_NOZORDER)?;
                        layout.y += two - layout.measure(&HSTRING::from(text), Font::Text, full).cy;
                    }
                }
            }
            Block::Soft(text) => {
                layout.y += layout.px(4);
                layout.add(text, Font::Small, margin, full, theme.soft, theme.page)?;
            }
            Block::Heading(text) => {
                layout.y += layout.px(14);
                layout.add(text, Font::Strong, margin, full, theme.text, theme.page)?;
            }
            Block::Bullets(items) => {
                let indent = layout.px(16);
                for item in items {
                    layout.y += layout.px(3);
                    let middle = layout.y + layout.measure(&"x".into(), Font::Text, full).cy / 2;
                    layout.marks.push(Mark::Bullet(margin + layout.px(5), middle));
                    layout.add(item, Font::Text, margin + indent, full - indent, theme.text, theme.page)?;
                }
            }
            Block::Note { lead, text } => {
                layout.y += layout.px(14);
                let (top, pad) = (layout.y, layout.px(12));
                layout.y += layout.px(10);
                layout.add(lead, Font::Strong, margin + pad, full - pad * 2, theme.note_lead, theme.note)?;
                if !text.is_empty() {
                    layout.add(text, Font::Text, margin + pad, full - pad * 2, theme.text, theme.note)?;
                }
                layout.y += layout.px(10);
                let area = RECT { left: margin, top, right: margin + full, bottom: layout.y };
                layout.marks.push(Mark::Note(area));
            }
        }
    }
    if page.has_progress {
        layout.y += layout.px(6);
        unsafe {
            let (style, height) = (WS_CHILD | WS_VISIBLE | WINDOW_STYLE(PBS_SMOOTH | PBS_MARQUEE), layout.px(5));
            let parent = Some(layout.content);
            let id = Some(HMENU(std::ptr::without_provenance_mut(PROGRESS as usize)));
            let bar = CreateWindowExW(
                Default::default(),
                PROGRESS_CLASSW,
                w!("Progress"),
                style,
                margin,
                layout.y,
                full,
                height,
                parent,
                id,
                None,
                None,
            )?;
            // Windows' own look for it is always green.
            let _ = SetWindowTheme(bar, w!(""), w!(""));
            SetWindowLongPtrW(bar, GWL_EXSTYLE, 0);
            SendMessageW(bar, PBM_SETBARCOLOR, None, Some(LPARAM(color(theme.main).0 as isize)));
            SendMessageW(bar, PBM_SETBKCOLOR, None, Some(LPARAM(color(theme.line).0 as isize)));
            SendMessageW(bar, PBM_SETMARQUEE, Some(WPARAM(1)), Some(LPARAM(30)));
            layout.y += height;
        }
    }
    Ok(())
}

/// The dark or light title bar, in the colour of the page.
fn frame(window: HWND, theme: &Theme) {
    let dark = BOOL::from(theme.is_dark);
    let caption = color(theme.page);
    unsafe {
        let _ = DwmSetWindowAttribute(window, DWMWA_USE_IMMERSIVE_DARK_MODE, (&raw const dark).cast(), 4);
        let _ = DwmSetWindowAttribute(window, DWMWA_CAPTION_COLOR, (&raw const caption).cast(), 4);
    }
}

fn work_area(window: HWND) -> RECT {
    unsafe {
        let is_shown = app(|app| app.is_shown) == Some(true);
        let monitor = if is_shown {
            MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST)
        } else {
            let mut mouse = POINT::default();
            let _ = GetCursorPos(&mut mouse);
            MonitorFromPoint(mouse, MONITOR_DEFAULTTONEAREST)
        };
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(monitor, &mut info);
        info.rcWork
    }
}

/// In the middle of the screen at first. After that its top stays where it is, unless the bottom would be cut off.
fn place(window: HWND, width: i32, height: i32, area: RECT) -> Result<()> {
    unsafe {
        let mut now = RECT::default();
        GetWindowRect(window, &mut now)?;
        let (mut x, mut y) = (now.left, now.top);
        if app(|app| app.is_shown) != Some(true) {
            x = area.left + (area.right - area.left - width) / 2;
            y = area.top + (area.bottom - area.top - height) / 2;
        }
        y = y.min(area.bottom - height).max(area.top);
        SetWindowPos(window, None, x, y, width, height, SWP_NOZORDER | SWP_NOACTIVATE)
    }
}

/// Whether it's the coloured one.
fn is_main(buttons: &[Button], index: usize) -> bool {
    let button = &buttons[index];
    index + 1 == buttons.len() && button.action != Action::Cancel && button.label != "Close"
}

fn add_buttons(window: HWND, layout: &Layout, page: &Page, width: i32, top: i32) -> Result<()> {
    let (least, height) = (layout.px(BUTTON.0), layout.px(BUTTON.1));
    let gap = layout.px(8);
    let widths = page.buttons.iter().map(|button| {
        let text = layout.measure(&HSTRING::from(&button.label), Font::Text, i32::MAX / 2).cx;
        (text + layout.px(28)).max(least)
    });
    let widths: Vec<i32> = widths.collect();
    let mut x = width - layout.px(MARGIN) - widths.iter().sum::<i32>() - gap * (widths.len() as i32 - 1).max(0);
    let y = top + (layout.px(FOOTER) - height) / 2 + 1;
    unsafe {
        let mut last = HWND::default();
        for (index, (button, width)) in page.buttons.iter().zip(&widths).enumerate() {
            let is_last = index + 1 == page.buttons.len();
            let kind = if is_last && !page.has_progress { BS_DEFPUSHBUTTON } else { BS_PUSHBUTTON };
            let style = WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(kind as u32);
            let id = Some(HMENU(std::ptr::without_provenance_mut(FIRST_BUTTON + index)));
            // In here, & would underline the next letter.
            let label = HSTRING::from(button.label.replace('&', "&&"));
            last = CreateWindowExW(
                Default::default(),
                w!("BUTTON"),
                &label,
                style,
                x,
                y,
                *width,
                height,
                Some(window),
                id,
                None,
                None,
            )?;
            SendMessageW(last, WM_SETFONT, Some(WPARAM(layout.fonts[Font::Text as usize].0 as usize)), None);
            x += width + gap;
        }
        // While something happens, a second Enter shouldn't cancel it right away.
        let main = if page.has_progress { 0 } else { FIRST_BUTTON + page.buttons.len() - 1 };
        SendMessageW(window, DM_SETDEFID, Some(WPARAM(main)), None);
        let _ = SetFocus(Some(if page.has_progress { layout.content } else { last }));
    }
    Ok(())
}

// Scrolling.

/// Moves the page so that `to` is at its top, or as close to that as there's page.
fn scroll(to: i32) {
    let Some((content, by, at)) = paint(|paint| {
        let to = to.clamp(0, (paint.height - paint.shown).max(0));
        let by = paint.scrolled - to;
        paint.scrolled = to;
        (paint.content, by, to)
    }) else {
        return;
    };
    if by != 0 {
        unsafe {
            let info =
                SCROLLINFO { cbSize: size_of::<SCROLLINFO>() as u32, fMask: SIF_POS, nPos: at, ..Default::default() };
            SetScrollInfo(content, SB_VERT, &info, true);
            ScrollWindowEx(content, 0, by, None, None, None, None, SW_SCROLLCHILDREN | SW_INVALIDATE | SW_ERASE);
            let _ = UpdateWindow(content);
        }
    }
}

fn scroll_by(lines: i32) {
    if let Some(to) = paint(|paint| paint.scrolled + lines * 24 * paint.dpi / 96) {
        scroll(to);
    }
}

/// False if the key does something else.
fn scroll_with_key(key: u16) -> bool {
    let Some((at, shown, height)) = paint(|paint| (paint.scrolled, paint.shown, paint.height)) else { return false };
    if height <= shown {
        return false;
    }
    match VIRTUAL_KEY(key) {
        VK_UP => scroll_by(-1),
        VK_DOWN => scroll_by(1),
        VK_PRIOR => scroll(at - shown * 9 / 10),
        VK_NEXT => scroll(at + shown * 9 / 10),
        VK_HOME => scroll(0),
        VK_END => scroll(height),
        _ => return false,
    }
    true
}

unsafe extern "system" fn scrolling(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        WM_CTLCOLORSTATIC => {
            let found = paint(|paint| {
                let (_, text, behind) = *paint.text.iter().find(|(label, ..)| *label == l.0)?;
                unsafe {
                    let to = HDC(w.0 as *mut _);
                    SetTextColor(to, color(text));
                    SetBkColor(to, color(behind));
                }
                Some(if behind == paint.theme.note { paint.note } else { paint.page })
            });
            if let Some(Some(brush)) = found {
                return LRESULT(brush.0 as isize);
            }
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            unsafe {
                let mut info = PAINTSTRUCT::default();
                let to = BeginPaint(window, &mut info);
                paint(|paint| paint.draw(to, &info.rcPaint));
                let _ = EndPaint(window, &info);
            }
            return LRESULT(0);
        }
        WM_VSCROLL => {
            let (at, shown, height) = paint(|paint| (paint.scrolled, paint.shown, paint.height)).unwrap_or_default();
            match SCROLLBAR_COMMAND((w.0 & 0xFFFF) as i32) {
                SB_LINEUP => scroll_by(-1),
                SB_LINEDOWN => scroll_by(1),
                SB_PAGEUP => scroll(at - shown),
                SB_PAGEDOWN => scroll(at + shown),
                SB_TOP => scroll(0),
                SB_BOTTOM => scroll(height),
                SB_THUMBTRACK => {
                    let mut info = SCROLLINFO {
                        cbSize: size_of::<SCROLLINFO>() as u32,
                        fMask: SIF_TRACKPOS,
                        ..Default::default()
                    };
                    if unsafe { GetScrollInfo(window, SB_VERT, &mut info) }.is_ok() {
                        scroll(info.nTrackPos);
                    }
                }
                _ => {}
            }
            return LRESULT(0);
        }
        _ => {}
    }
    unsafe { DefWindowProcW(window, message, w, l) }
}

impl Paint {
    /// What's behind and between the texts.
    fn draw(&self, to: HDC, area: &RECT) {
        let up = |area: &RECT| RECT { top: area.top - self.scrolled, bottom: area.bottom - self.scrolled, ..*area };
        unsafe {
            FillRect(to, area, self.page);
            for mark in &self.marks {
                match mark {
                    Mark::Bullet(x, y) => {
                        let (size, y) = (self.dpi * 5 / 96, y - self.scrolled);
                        let area = RECT { left: *x, top: y - size / 2, right: x + size, bottom: y - size / 2 + size };
                        self.rounded(to, &area, size, self.theme.text, self.theme.text);
                    }
                    Mark::Note(area) => {
                        let line = if self.is_plain { self.theme.line } else { self.theme.note };
                        self.rounded(to, &up(area), self.dpi * 6 / 96, self.theme.note, line);
                    }
                    Mark::Picture(picture, x, y, height) => picture.draw(to, *x, y - self.scrolled, *height),
                    Mark::Warning(area) => {
                        let mut area = up(area);
                        self.rounded(to, &area, self.dpi * 12 / 96, self.theme.page, self.theme.bad);
                        text(to, "!", self.fonts[Font::Sign as usize], self.theme.bad, &mut area);
                    }
                }
            }
        }
    }

    fn rounded(&self, to: HDC, area: &RECT, radius: i32, inside: Rgb, line: Rgb) {
        unsafe {
            let (brush, pen) =
                (CreateSolidBrush(color(inside)), CreatePen(PS_SOLID, (self.dpi / 96).max(1), color(line)));
            let old = [SelectObject(to, brush.into()), SelectObject(to, pen.into())];
            let _ = RoundRect(to, area.left, area.top, area.right, area.bottom, radius * 2, radius * 2);
            for old in old {
                SelectObject(to, old);
            }
            let _ = DeleteObject(brush.into());
            let _ = DeleteObject(pen.into());
        }
    }

    fn draw_button(&self, info: &NMCUSTOMDRAW) {
        let index = info.hdr.idFrom - FIRST_BUTTON;
        let Some(button) = self.buttons.get(index) else { return };
        let theme = &self.theme;
        let has = |state: NMCUSTOMDRAW_DRAW_STATE_FLAGS| info.uItemState.contains(state);
        let (mut inside, mut line, mut on) = if is_main(&self.buttons, index) {
            (theme.main, theme.main, theme.on_main)
        } else {
            (theme.button, if self.is_plain { theme.text } else { theme.line }, theme.text)
        };
        if has(CDIS_DISABLED) {
            (inside, line, on) = (mix(inside, theme.footer, 0.6), theme.line, mix(on, theme.footer, 0.5));
        } else if has(CDIS_SELECTED) || has(CDIS_HOT) {
            inside = shade(inside, theme.footer, has(CDIS_SELECTED));
            if !self.is_plain {
                on = text_on(inside);
            }
        }
        unsafe {
            let mut area = info.rc;
            FillRect(info.hdc, &area, self.footer);
            let radius = self.dpi * 4 / 96;
            // Windows only wants this shown once someone uses the keyboard.
            let state = SendMessageW(info.hdr.hwndFrom, WM_QUERYUISTATE, None, None).0 as u32;
            if has(CDIS_FOCUS) && state & UISF_HIDEFOCUS == 0 {
                self.rounded(info.hdc, &area, radius + 2, theme.footer, theme.text);
                let gap = self.dpi * 3 / 96;
                let _ = InflateRect(&mut area, -gap, -gap);
            }
            self.rounded(info.hdc, &area, radius, inside, line);
            text(info.hdc, &button.label, self.fonts[Font::Text as usize], on, &mut area);
        }
    }
}

/// One line in the middle.
fn text(to: HDC, text: &str, font: HFONT, on: Rgb, area: &mut RECT) {
    unsafe {
        let old = SelectObject(to, font.into());
        SetBkMode(to, TRANSPARENT);
        SetTextColor(to, color(on));
        let mut text: Vec<u16> = text.encode_utf16().collect();
        DrawTextW(to, &mut text, area, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
        SelectObject(to, old);
    }
}

unsafe extern "system" fn dialog(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> isize {
    match message {
        WM_COMMAND => {
            let id = w.0 & 0xFFFF;
            if id == IDCANCEL.0 as usize {
                close(window); // Escape, or the X
            } else if id >= FIRST_BUTTON && (w.0 >> 16) as u32 == BN_CLICKED {
                let action = paint(|paint| paint.buttons.get(id - FIRST_BUTTON).map(|button| button.action));
                if let Some(Some(action)) = action {
                    act(window, action);
                }
            }
            1
        }
        WM_NEWS => {
            while let Some(Ok(news)) = app(|app| app.worker.news.try_recv()) {
                hear(window, news);
            }
            1
        }
        WM_BUILD => {
            build(window);
            1
        }
        WM_NOTIFY => {
            let header = unsafe { &*(l.0 as *const NMHDR) };
            if header.code == NM_CUSTOMDRAW && header.idFrom >= FIRST_BUTTON {
                let info = unsafe { &*(l.0 as *const NMCUSTOMDRAW) };
                if info.dwDrawStage == CDDS_PREPAINT {
                    paint(|paint| paint.draw_button(info));
                    unsafe {
                        SetWindowLongPtrW(
                            window,
                            WINDOW_LONG_PTR_INDEX(DWLP_MSGRESULT as i32),
                            CDRF_SKIPDEFAULT as isize,
                        )
                    };
                    return 1;
                }
            }
            0
        }
        WM_ERASEBKGND => {
            let filled = paint(|paint| unsafe {
                let (to, mut area) = (HDC(w.0 as *mut _), RECT::default());
                let _ = GetClientRect(window, &mut area);
                FillRect(to, &area, paint.footer);
                let line = CreateSolidBrush(color(paint.theme.line));
                let edge = RECT { top: paint.shown, bottom: paint.shown + 1, ..area };
                FillRect(to, &edge, line);
                let _ = DeleteObject(line.into());
            });
            filled.is_some() as isize
        }
        WM_CTLCOLORBTN | WM_CTLCOLORDLG => paint(|paint| paint.footer.0 as isize).unwrap_or(0),
        WM_MOUSEWHEEL => {
            scroll_by(-3 * i32::from((w.0 >> 16) as u16 as i16) / 120);
            1
        }
        WM_ACTIVATE if w.0 & 0xFFFF != 0 => {
            // The app may have been removed or started in the meantime.
            if app(|app| app.mode == Mode::Ready && app.is_shown) == Some(true)
                && let Some(new) = package_page()
                && app(|app| app.page != new) == Some(true)
            {
                show(window, new, Mode::Ready);
            }
            0
        }
        WM_DPICHANGED => {
            let area = unsafe { &*(l.0 as *const RECT) };
            // While it's being made, it's just been put where it belongs.
            if !IS_BUILDING.get() {
                let how = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
                let _ = unsafe { SetWindowPos(window, None, area.left, area.top, 0, 0, how) };
            }
            build(window);
            1
        }
        WM_SETTINGCHANGE | WM_SYSCOLORCHANGE => {
            // Dark mode or a contrast theme. While something is happening, the step would be lost.
            let is_quiet = app(|app| app.mode != Mode::Working && app.is_shown) == Some(true);
            let is_other =
                paint(|paint| paint.theme.is_dark != is_dark() || paint.is_plain != contrast_theme().is_some());
            if is_quiet && (is_other == Some(true) || message == WM_SYSCOLORCHANGE) {
                build(window);
            }
            0
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            1
        }
        _ => 0,
    }
}
