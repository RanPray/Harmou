//! Screens, layout, touch and motion, in dp. The layout follows Androi's app, and springs, scrolling and touch are
//! adapted from it (GPL-3.0). The look is Harmou's: solid red, cream, and liquid that moves with the real state.
use crate::graphics::{Driver, Settings as Graphics};
use crate::atlas::{Atlas, Weight::{self, *}};
use crate::gfx::Quad;
use crate::locale::Locale;
use crate::text::text;

const PAPER: u32 = 0xFAF3EE;
const CARD: u32 = 0xFFFCF9;
const TRACK: u32 = 0xF3E4DE;
const INK: u32 = 0x241B1B;
const MUTED: u32 = 0x735F5C;
const RED: u32 = 0xA51D34;
const DEEP: u32 = 0x7C1226;
const CREAM: u32 = 0xFFF7F0;
const BLUSH: u32 = 0xF9DFDA;
const AMBER: u32 = 0x9A5A12;

pub const REPOSITORY: &str = "https://github.com/RanPray/Harmou";

fn rgba(hex: u32, a: f32) -> [f32; 4] { [(hex >> 16) as u8 as f32 / 255.0, (hex >> 8) as u8 as f32 / 255.0, hex as u8 as f32 / 255.0, a] }
fn mix(a: u32, b: u32, t: f32) -> [f32; 4] { let (a, b) = (rgba(a, 1.0), rgba(b, 1.0)); std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t.clamp(0.0, 1.0)) }
fn gb(bytes: u64) -> String { format!("{:.1} GB", bytes as f64 / 1e9) }

/// What is on the phone, as the UI shows it. `Failed` holds the key of the text that says why.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Firmware {
    None,
    Downloading { done: u64, total: u64, waiting: bool },
    Checking(f32),
    Ready,
    Installing(f32),
    Installed,
    Failed(&'static str),
}

impl Firmware {
    /// How full the liquid stands.
    fn level(self) -> f32 {
        match self {
            Self::None | Self::Failed(_) => 0.0,
            Self::Downloading { done, total, .. } => done as f32 / total.max(1) as f32,
            Self::Checking(f) | Self::Installing(f) => f,
            Self::Ready | Self::Installed => 1.0,
        }
    }
    fn working(self) -> bool { matches!(self, Self::Downloading { waiting: false, .. } | Self::Checking(_) | Self::Installing(_)) }
    fn title(self) -> &'static str {
        match self {
            Self::None => "st_none",
            Self::Downloading { waiting: true, .. } => "st_wait",
            Self::Downloading { .. } => "st_down",
            Self::Checking(_) => "st_check",
            Self::Ready => "st_have",
            Self::Installing(_) => "st_install",
            Self::Installed => "st_done",
            Self::Failed(_) => "st_fail",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Level { Ok, Warn, Fail }

/// A program of HarmonyOS that Harker runs: what its screen shows. `stage` is the key of a text.
#[derive(Clone, PartialEq, Debug)]
pub struct Boot { pub title: &'static str, pub stage: &'static str, pub level: f32, pub line: String, pub end: Option<Result<(), ()>>, /** HarmonyOS has submitted a frame with a registered buffer. */ pub shown: bool }

/// One line of the device check. `title` and `note` are keys of texts.
pub struct Check { pub icon: &'static str, pub title: &'static str, pub value: String, pub note: &'static str, pub level: Level }

/// What the app around the UI has to do.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Event { Recheck, Download, Cancel, Import, Prepare, Remove, Source, Language(Option<Locale>), SetupDone, StorageSettings, TestHarker, Start, StopBoot, ShareLogs, Enter, SelectDriver(Driver), ImportDriver, ToggleMeter, NextRate }

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Screen { Setup(u8), Main(u8), Language, Boot, Drivers }

#[derive(Clone, Copy, PartialEq, Debug)]
enum Action { Go(Screen), Back, Tell(Event), AskRemove, CloseSheet, Nothing }

// ---------- Motion ----------

#[derive(Clone, Copy)]
struct Spring { x: f32, v: f32, target: f32, k: f32, c: f32 }

impl Spring {
    /// From damping ratio and response in seconds.
    fn new(x: f32, ratio: f32, response: f32) -> Self {
        let w = std::f32::consts::TAU / response;
        Spring { x, v: 0.0, target: x, k: w * w, c: 2.0 * ratio * w }
    }
    fn snap(&mut self, x: f32) { (self.x, self.v, self.target) = (x, 0.0, x); }
    fn step(&mut self, dt: f32) -> bool {
        // Small steps keep a stiff spring stable at any frame rate.
        let n = (dt / 0.004).ceil().max(1.0);
        for _ in 0..n as usize {
            self.v += (-self.k * (self.x - self.target) - self.c * self.v) * dt / n;
            self.x += self.v * dt / n;
        }
        let moving = (self.x - self.target).abs() > 0.0005 || self.v.abs() > 0.002;
        if !moving { self.snap(self.target); }
        moving
    }
}

#[derive(Default, Clone, Copy)]
struct Scroll { y: f32, vel: f32, max: f32, held: bool }

impl Scroll {
    fn step(&mut self, dt: f32) -> bool {
        if self.held { return false; }
        let mut moving = self.vel.abs() > 1.0;
        if moving { self.y += self.vel * dt; self.vel *= (-dt * 2.2).exp(); } else { self.vel = 0.0; }
        let inside = self.y.clamp(0.0, self.max.max(0.0));
        if self.y != inside {
            self.y += (inside - self.y) * (1.0 - (-dt * 14.0).exp());
            self.vel *= 0.6;
            if (self.y - inside).abs() < 0.3 { self.y = inside; } else { moving = true; }
        }
        moving
    }
}

// ---------- Drawing ----------

struct Draw<'a> {
    quads: Vec<Quad>,
    atlas: &'a mut Atlas,
    /// Pixels in a dp, and the width of the screen in dp.
    s: f32,
    w: f32,
    /// Arabic: everything is laid out from the right.
    rtl: bool,
    /// Offset and opacity of the page being drawn.
    ox: f32,
    alpha: f32,
    locale: Locale,
}

impl Draw<'_> {
    fn t(&self, key: &str) -> &'static str { text(self.locale, key) }
    fn px(&self, x: f32, y: f32, w: f32, h: f32) -> [f32; 4] {
        let x = if self.rtl { self.w - x - w } else { x } + self.ox;
        [x * self.s, y * self.s, w * self.s, h * self.s]
    }
    fn push(&mut self, mut q: Quad) {
        q.color[3] *= self.alpha;
        if q.params[1] != 4.0 { q.color2[3] *= self.alpha; }
        self.quads.push(q);
    }
    fn fill(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, c: [f32; 4]) {
        self.push(Quad { rect: self.px(x, y, w, h), color: c, params: [r * self.s, 0.0, 0.0, 0.0], ..Default::default() });
    }
    fn fade(&mut self, y: f32, h: f32, top: [f32; 4], bottom: [f32; 4]) {
        self.push(Quad { rect: self.px(0.0, y, self.w, h), color: top, color2: bottom, params: [0.0, 2.0, 0.0, 0.0], ..Default::default() });
    }
    fn shadow(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, soft: f32, a: f32) {
        self.push(Quad { rect: self.px(x, y, w, h), color: rgba(0x5A1420, a), params: [r * self.s, 3.0, soft * self.s, 0.0], ..Default::default() });
    }
    /// A body of liquid, `level` full, with waves `height` high.
    #[allow(clippy::too_many_arguments)]
    fn liquid(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, level: f32, height: f32, t: f32, near: u32, far: [f32; 4]) {
        let s = self.s;
        self.push(Quad { rect: self.px(x, y, w, h), data: [level, height * s, w * 0.85 * s, 0.0], color: rgba(near, 1.0), color2: far, params: [r * s, 4.0, 0.0, t] });
    }
    fn light(&mut self, (x, y, w, h): (f32, f32, f32, f32), r: f32, at: (f32, f32), c: u32, a: f32) {
        let s = self.s;
        let rect = self.px(x, y, w, h);
        let data = [at.0 * s - rect[0], at.1 * s - rect[1], (w * 0.55).clamp(70.0, 190.0) * s, 0.0];
        self.push(Quad { rect, data, color: rgba(c, a), params: [r * s, 6.0, 0.0, 0.0], ..Default::default() });
    }
    fn ring(&mut self, x: f32, y: f32, size: f32, width: f32, full: f32, c: [f32; 4]) {
        let s = self.s;
        self.push(Quad { rect: self.px(x, y, size, size), color: c, params: [size * s, 7.0, width * s, full], ..Default::default() });
    }
    fn width(&mut self, px: f32, f: Weight, t: &str) -> f32 { self.atlas.measure(f, px * self.s, t) / self.s }
    fn text(&mut self, x: f32, y: f32, px: f32, f: Weight, c: [f32; 4], t: &str) -> f32 {
        let (s, w) = (self.s, self.width(px, f, t));
        let at = self.px(x, y, w, 0.0);
        for (rect, data) in self.atlas.layout(f, px * s, t, at[0], at[1]) {
            self.push(Quad { rect, data, color: c, params: [0.0, 1.0, 0.0, 0.0], ..Default::default() });
        }
        w
    }
    /// Smaller where it has less room than it needs.
    fn fit(&mut self, x: f32, y: f32, px: f32, f: Weight, c: [f32; 4], t: &str, max: f32) -> f32 {
        let k = (max / self.width(px, f, t).max(1.0)).min(1.0);
        self.text(x, y + px * (1.0 - k) * 0.6, px * k, f, c, t)
    }
    fn end(&mut self, right: f32, y: f32, px: f32, f: Weight, c: [f32; 4], t: &str, max: f32) {
        let w = self.width(px, f, t).min(max);
        self.fit(right - w, y, px, f, c, t, max);
    }
    fn center(&mut self, cx: f32, y: f32, px: f32, f: Weight, c: [f32; 4], t: &str, max: f32) {
        let w = self.width(px, f, t).min(max);
        self.fit(cx - w / 2.0, y, px, f, c, t, max);
    }
    fn lines(&mut self, px: f32, f: Weight, t: &str, max: f32) -> Vec<String> {
        let (mut out, mut line) = (vec![], String::new());
        for piece in pieces(t) {
            let longer = format!("{line}{piece}");
            if !line.is_empty() && self.width(px, f, longer.trim_end()) > max {
                out.push(line.trim_end().to_owned());
                line = piece.into();
            } else { line = longer; }
        }
        out.push(line.trim_end().to_owned());
        out
    }
    /// A paragraph; returns its height.
    fn para(&mut self, x: f32, y: f32, px: f32, f: Weight, c: [f32; 4], t: &str, max: f32) -> f32 {
        let lines = self.lines(px, f, t, max);
        for (i, l) in lines.iter().enumerate() { self.text(x, y + i as f32 * px * 1.4, px, f, c, l); }
        lines.len() as f32 * px * 1.4
    }
    fn icon(&mut self, name: &'static str, x: f32, y: f32, size: f32, c: [f32; 4]) {
        let name = match name { "chevron-right" if self.rtl => "chevron-left", "chevron-left" if self.rtl => "chevron-right", n => n };
        let g = self.atlas.icon(name, size * self.s);
        let at = self.px(x, y, size, size);
        self.push(Quad { rect: [at[0].round(), at[1].round(), g.w, g.h], data: g.uv, color: c, params: [0.0, 1.0, 0.0, 0.0], ..Default::default() });
    }
    fn logo(&mut self, x: f32, y: f32, size: f32, t: f32) {
        self.fill(x, y, size, size, size * 0.3, rgba(DEEP, 1.0));
        self.liquid(x, y, size, size, size * 0.3, 0.72, size * 0.045, t, RED, rgba(0xC4384F, 0.55));
        self.icon("harmou", x + size * 0.24, y + size * 0.24, size * 0.52, rgba(CREAM, 1.0));
    }
}

/// Where a line may break: after a space, and between Chinese or Japanese characters unless punctuation follows.
fn pieces(t: &str) -> Vec<&str> {
    let cjk = |c: char| matches!(c, '\u{3000}'..='\u{30FF}' | '\u{3400}'..='\u{9FFF}' | '\u{FF00}'..='\u{FFEF}');
    let (mut out, mut from) = (vec![], 0);
    let mut it = t.char_indices().peekable();
    while let Some((_, c)) = it.next() {
        let Some(&(at, next)) = it.peek() else { break };
        if c == ' ' && next != ' ' || (cjk(c) || cjk(next)) && !"、。，．！？：；）」』”％ーっゃゅょッャュョ".contains(next) && !"（「『“".contains(c) && next != ' ' {
            out.push(&t[from..at]);
            from = at;
        }
    }
    out.push(&t[from..]);
    out
}

// ---------- The app ----------

struct Hit { x: f32, y: f32, w: f32, h: f32, a: Action }
struct Touch { id: u64, x0: f32, y0: f32, y: f32, drag: bool, hit: Option<Action>, last: f32 }

#[derive(Clone, Copy, PartialEq)]
enum Kind { Primary, Soft, Off }

pub struct Ui {
    pub w: f32,
    pub h: f32,
    pub top: f32,
    pub bottom: f32,
    pub firmware: Firmware,
    pub checks: Vec<Check>,
    pub free: Option<u64>,
    pub boot: Option<Boot>,
    pub version: String,
    pub graphics: Graphics,
    pub boot_waiting: bool,
    pub boot_stopping: bool,
    /// The phone's language, and the one chosen in Settings.
    pub phone: Locale,
    pub chosen: Option<Locale>,
    /// False when Android's animations are off.
    pub motion: bool,
    screen: Screen,
    before: Option<Screen>,
    /// The new page comes from the right (1), from the left (-1), or up through the old one (0).
    way: f32,
    page: Spring,
    tab: Spring,
    press: Spring,
    pressed: Action,
    finger: (f32, f32),
    level: Spring,
    swell: Spring,
    capsule: Spring,
    sheet: Spring,
    time: f32,
    /// The red of the start, which grows out of the button that was pressed.
    flood: Spring,
    source: (f32, f32),
    scroll: [Scroll; 7],
    hits: Vec<Hit>,
    touch: Option<Touch>,
    events: Vec<Event>,
}

const BAR: f32 = 64.0;

impl Ui {
    pub fn new(setup_done: bool) -> Self {
        Ui {
            w: 393.0, h: 852.0, top: 0.0, bottom: 0.0,
            firmware: Firmware::None,
            checks: vec![],
            free: None,
            boot: None,
            version: String::new(),
            graphics: Graphics::default(),
            boot_waiting: false,
            boot_stopping: false,
            phone: Locale::English,
            chosen: None,
            motion: true,
            screen: if setup_done { Screen::Main(0) } else { Screen::Setup(0) },
            before: None,
            way: 0.0,
            page: Spring::new(1.0, 0.92, 0.42),
            tab: Spring::new(0.0, 0.72, 0.42),
            press: Spring::new(0.0, 0.5, 0.34),
            pressed: Action::Nothing,
            finger: (0.0, 0.0),
            level: Spring::new(0.0, 0.8, 0.9),
            swell: Spring::new(0.0, 1.0, 0.8),
            capsule: Spring::new(0.0, 0.7, 0.45),
            sheet: Spring::new(0.0, 0.82, 0.4),
            time: 0.0,
            flood: Spring::new(0.0, 0.9, 0.55),
            source: (0.0, 0.0),
            scroll: [Scroll::default(); 7],
            hits: vec![],
            touch: None,
            events: vec![],
        }
    }

    pub fn locale(&self) -> Locale { self.chosen.unwrap_or(self.phone) }
    pub fn take_events(&mut self) -> Vec<Event> { std::mem::take(&mut self.events) }

    pub fn show(&mut self, to: Screen) {
        if to == self.screen { return; }
        self.way = match (self.screen, to) {
            (Screen::Setup(a), Screen::Setup(b)) => if b > a { 1.0 } else { -1.0 },
            (_, Screen::Boot) => { self.source = self.finger; self.time = 0.0; 0.0 }
            (_, Screen::Language | Screen::Drivers) => 1.0,
            (Screen::Language | Screen::Drivers, _) => -1.0,
            _ => 0.0,
        };
        if let Screen::Main(n) = to { self.tab.target = n as f32; }
        self.before = Some(std::mem::replace(&mut self.screen, to));
        (self.page.x, self.page.v, self.page.target) = (0.0, 0.0, 1.0);
        self.scroll[slot(to)] = Scroll::default();
    }

    /// False when nothing is left to go back to.
    pub fn back(&mut self) -> bool {
        if self.sheet.target > 0.0 { self.sheet.target = 0.0; return true; }
        match self.screen {
            Screen::Setup(n) if n > 0 => self.show(Screen::Setup(n - 1)),
            Screen::Main(n) if n > 0 => self.show(Screen::Main(0)),
            Screen::Language | Screen::Drivers => self.show(Screen::Main(2)),
            // HarmonyOS goes on behind other apps; its button stops it.
            Screen::Boot if self.boot.as_ref().is_some_and(|b| b.title == "boot_title" && b.end.is_none()) => self.show(Screen::Main(0)),
            Screen::Boot => { self.events.push(Event::StopBoot); self.boot = None; self.show(Screen::Main(2)); }
            _ => return false,
        }
        true
    }

    /// Moves everything on by `dt` seconds; true while another frame is needed.
    pub fn update(&mut self, dt: f32) -> bool {
        let boot = self.boot.as_ref().filter(|_| self.screen == Screen::Boot);
        self.level.target = boot.map_or(self.firmware.level(), |b| b.level);
        self.swell.target = if boot.map_or(self.firmware.working(), |b| b.end.is_none()) { 1.0 } else { 0.0 };
        self.flood.target = if self.screen == Screen::Boot { 1.0 } else { 0.0 };
        let elsewhere = matches!(self.screen, Screen::Main(1 | 2));
        self.capsule.target = if elsewhere && self.firmware.working() { 1.0 } else { 0.0 };
        let springs = [&mut self.page, &mut self.tab, &mut self.press, &mut self.level, &mut self.swell, &mut self.capsule, &mut self.sheet, &mut self.flood];
        let mut moving = false;
        for s in springs { if self.motion { moving |= s.step(dt); } else { s.snap(s.target); } }
        for s in &mut self.scroll { moving |= s.step(dt); }
        if self.page.x >= 0.999 { self.before = None; }
        if let Some(t) = &mut self.touch { t.last += dt; }
        // The liquid runs while there is work; at rest the last wave settles and the app sleeps.
        if self.motion && (self.swell.x > 0.001 || moving) { self.time += dt * (0.6 + 1.5 * self.swell.x); }
        moving || self.motion && self.swell.x > 0.001
    }

    pub fn touch(&mut self, id: u64, phase: u8, x: f32, y: f32) {
        match phase {
            0 if self.touch.is_none() => {
                let hit = self.hits.iter().rev().find(|h| x >= h.x && x <= h.x + h.w && y >= h.y && y <= h.y + h.h).map(|h| h.a);
                if let Some(a) = hit { self.pressed = a; self.press.target = 1.0; }
                self.finger = (x, y);
                self.scroll[slot(self.screen)].vel = 0.0;
                self.touch = Some(Touch { id, x0: x, y0: y, y, drag: false, hit, last: 0.0 });
            }
            1 => {
                let Some(t) = self.touch.as_mut().filter(|t| t.id == id) else { return };
                self.finger = (x, y);
                if !t.drag && ((y - t.y0).abs() > 8.0 || (x - t.x0).abs() > 8.0) { t.drag = true; t.hit = None; self.press.target = 0.0; }
                if t.drag && self.sheet.target == 0.0 {
                    let (dy, s) = (y - t.y, &mut self.scroll[slot(self.screen)]);
                    s.held = true;
                    s.y -= if s.y < 0.0 || s.y > s.max { dy * 0.45 } else { dy };
                    if t.last > 0.0 { s.vel = (-dy / t.last).clamp(-4000.0, 4000.0); t.last = 0.0; }
                }
                t.y = y;
            }
            2 | 3 => {
                let Some(t) = self.touch.take_if(|t| t.id == id) else { return };
                let s = &mut self.scroll[slot(self.screen)];
                s.held = false;
                if t.last > 0.1 { s.vel = 0.0; }
                self.press.target = 0.0;
                // A touch that Android took away (3) presses nothing.
                if let (2, Some(a)) = (phase, t.hit) { self.act(a); }
            }
            _ => {}
        }
    }

    fn act(&mut self, a: Action) {
        match a {
            Action::Go(s) => self.show(s),
            Action::Back => { self.back(); }
            Action::AskRemove => self.sheet.target = 1.0,
            Action::CloseSheet => self.sheet.target = 0.0,
            Action::Tell(e) => {
                if e == Event::Remove { self.sheet.target = 0.0; }
                if let Event::Language(l) = e { self.chosen = l; }
                self.events.push(e);
                match e {
                    Event::SetupDone => self.show(Screen::Main(0)),
                    Event::TestHarker | Event::Start => self.show(Screen::Boot),
                    Event::StopBoot => {}
                    _ => {}
                }
            }
            Action::Nothing => {}
        }
    }

    /// The frame for the present state, as quads over the returned colour.
    pub fn build(&mut self, atlas: &mut Atlas, scale: f32) -> (Vec<Quad>, [f32; 4]) {
        let locale = self.locale();
        atlas.set_locale(locale);
        let mut d = Draw { quads: vec![], atlas, s: scale, w: self.w, rtl: locale == Locale::Arabic, ox: 0.0, alpha: 1.0, locale };
        let side = if d.rtl { -self.way } else { self.way };
        let t = self.page.x;
        if let Some(old) = self.before {
            d.ox = -side * t * 0.28 * self.w;
            d.alpha = (1.0 - 1.6 * t).clamp(0.0, 1.0);
            self.draw(&mut d, old);
        }
        self.hits.clear();
        d.ox = side * (1.0 - t) * self.w;
        d.alpha = if side == 0.0 { (1.6 * t - 0.6).clamp(0.0, 1.0) } else { 1.0 };
        if self.flood.x > 0.002 { self.flood(&mut d); }
        self.draw(&mut d, self.screen);
        (d.ox, d.alpha) = (0.0, 1.0);
        if let Screen::Main(_) = self.screen { self.bar(&mut d); }
        self.status_capsule(&mut d);
        if self.sheet.x > 0.002 { self.remove_sheet(&mut d); }
        if d.rtl { for h in &mut self.hits { h.x = self.w - h.x - h.w; } }
        (d.quads, rgba(PAPER, 1.0))
    }

    fn draw(&mut self, d: &mut Draw, screen: Screen) {
        match screen {
            Screen::Setup(n) => self.setup(d, n),
            Screen::Main(0) => self.home(d),
            Screen::Main(1) => self.device(d),
            Screen::Main(_) => self.settings(d),
            Screen::Language => self.language(d),
            Screen::Boot => self.boot(d),
            Screen::Drivers => self.drivers(d),
        }
    }

    fn hit(&mut self, x: f32, y: f32, w: f32, h: f32, a: Action) { self.hits.push(Hit { x, y, w, h, a }); }
    fn pressing(&self, a: Action) -> f32 { if self.pressed == a { self.press.x } else { 0.0 } }

    fn card(&self, d: &mut Draw, x: f32, y: f32, w: f32, h: f32) {
        d.shadow(x, y + 6.0, w, h - 4.0, 30.0, 16.0, 0.07);
        d.fill(x, y, w, h, 30.0, rgba(CARD, 1.0));
    }

    /// Gives way under the finger, wider and flatter like a drop, lights up there, and springs back.
    #[allow(clippy::too_many_arguments)]
    fn button(&mut self, d: &mut Draw, x: f32, y: f32, w: f32, h: f32, icon: Option<&'static str>, label: &str, kind: Kind, a: Action) {
        let p = if kind == Kind::Off { 0.0 } else { self.hit(x, y, w, h, a); self.pressing(a) };
        let (x, y, w, h) = (x - 2.0 * p, y + 2.5 * p, w + 4.0 * p, h - 5.0 * p);
        let (fill, c) = match kind { Kind::Primary => (RED, CREAM), Kind::Soft => (BLUSH, RED), Kind::Off => (TRACK, MUTED) };
        d.fill(x, y, w, h, h / 2.0, rgba(fill, 1.0));
        if p > 0.01 { d.light((x, y, w, h), h / 2.0, self.finger, if kind == Kind::Primary { 0xFFB9AE } else { 0xFFFFFF }, 0.55 * p.min(1.0)); }
        let size = if h > 46.0 { 16.5 } else { 15.0 };
        let room = w - 28.0 - if icon.is_some() { 28.0 } else { 0.0 };
        let tw = d.width(size, Bold, label).min(room);
        let mut lx = x + (w - tw) / 2.0;
        if let Some(i) = icon {
            lx += 14.0;
            d.icon(i, lx - 28.0, y + h / 2.0 - 10.0, 20.0, rgba(c, 1.0));
        }
        d.fit(lx, y + h / 2.0 - size * 0.62, size, Bold, rgba(c, 1.0), label, room);
    }

    fn title(&self, d: &mut Draw, y: f32, t: &str, sub: &str) -> f32 {
        let h = d.para(24.0, y, 32.0, Black, rgba(INK, 1.0), t, self.w - 48.0);
        y + h + 4.0 + d.para(24.0, y + h + 4.0, 15.0, Medium, rgba(MUTED, 1.0), sub, self.w - 48.0) + 18.0
    }

    // ----- Setup -----

    fn setup(&mut self, d: &mut Draw, step: u8) {
        let y0 = self.top + 18.0 - self.scroll[3].y;
        let (x, w) = (16.0, self.w - 32.0);
        let label = d.t("step").replace("%1$s", &(step + 1).to_string());
        d.text(24.0, y0, 13.0, Bold, rgba(MUTED, 1.0), &label);
        for i in 0..3 {
            let on = i <= step;
            d.fill(self.w - 24.0 - 84.0 + i as f32 * 29.0, y0 + 5.0, 26.0, 6.0, 3.0, rgba(if on { RED } else { TRACK }, 1.0));
        }
        let y = y0 + 38.0;
        let end = match step {
            0 => self.welcome(d, y, x, w),
            1 => { let (t, s) = (d.t("check"), d.t("requirement")); let y = self.title(d, y, t, s); self.check_list(d, y, x, w) }
            _ => {
                let (t, s) = (d.t("fw_title"), d.t("fw_text"));
                let y = self.title(d, y, t, s);
                let end = self.firmware_card(d, y, x, w) + 16.0;
                let note = d.t("fw_note");
                end + d.para(x + 8.0, end, 12.5, Medium, rgba(MUTED, 1.0), note, w - 16.0)
            }
        };
        let by = self.h - self.bottom - 16.0 - 54.0;
        self.scroll[3].max = (end + self.scroll[3].y - (by - 20.0)).max(0.0);
        d.fade(by - 40.0, 34.0, rgba(PAPER, 0.0), rgba(PAPER, 1.0));
        d.fill(0.0, by - 6.0, self.w, self.h - by + 6.0, 0.0, rgba(PAPER, 1.0));
        let half = (w - 12.0) / 2.0;
        match step {
            0 => { let t = d.t("get_started"); self.button(d, x, by, w, 54.0, None, t, Kind::Primary, Action::Go(Screen::Setup(1))); }
            1 => {
                let (again, on) = (d.t("recheck"), d.t("continue"));
                self.button(d, x, by, half, 54.0, Some("refresh-cw"), again, Kind::Soft, Action::Tell(Event::Recheck));
                self.button(d, x + half + 12.0, by, half, 54.0, None, on, Kind::Primary, Action::Go(Screen::Setup(2)));
            }
            _ => {
                let have = matches!(self.firmware, Firmware::Ready | Firmware::Installing(_) | Firmware::Installed);
                let t = d.t(if have { "finish" } else { "finish_later" });
                self.button(d, x, by, w, 54.0, None, t, if have { Kind::Primary } else { Kind::Soft }, Action::Tell(Event::SetupDone));
            }
        }
    }

    fn welcome(&mut self, d: &mut Draw, y: f32, x: f32, w: f32) -> f32 {
        let cx = self.w / 2.0;
        d.shadow(cx - 62.0, y + 30.0, 124.0, 120.0, 37.0, 22.0, 0.22);
        d.logo(cx - 62.0, y + 18.0, 124.0, self.time + 0.8);
        d.center(cx, y + 166.0, 42.0, Black, rgba(INK, 1.0), "Harmou", w);
        for (i, k) in ["tagline", "tagline2"].into_iter().enumerate() {
            let t = d.t(k);
            d.center(cx, y + 222.0 + 24.0 * i as f32, 16.5, Medium, rgba(MUTED, 1.0), t, w);
        }
        let y = y + 294.0;
        let rows = [("smartphone", "w1", "w1s"), ("shield-check", "w2", "w2s"), ("download", "w3", "w3s")];
        let h = rows.len() as f32 * 68.0 + 16.0;
        self.card(d, x, y, w, h);
        for (i, (icon, t, s)) in rows.into_iter().enumerate() {
            let ry = y + 14.0 + i as f32 * 68.0;
            d.fill(x + 16.0, ry + 6.0, 42.0, 42.0, 15.0, rgba(RED, 1.0));
            d.icon(icon, x + 27.0, ry + 17.0, 20.0, rgba(CREAM, 1.0));
            let (t, s) = (d.t(t), d.t(s));
            d.fit(x + 72.0, ry + 7.0, 16.0, Bold, rgba(INK, 1.0), t, w - 88.0);
            d.fit(x + 72.0, ry + 29.0, 13.0, Medium, rgba(MUTED, 1.0), s, w - 88.0);
        }
        let legal = d.t("legal");
        y + h + 16.0 + d.para(x + 8.0, y + h + 16.0, 12.0, Medium, rgba(MUTED, 1.0), legal, w - 16.0)
    }

    fn check_list(&mut self, d: &mut Draw, y: f32, x: f32, w: f32) -> f32 {
        let notes: Vec<Vec<String>> = self.checks.iter().map(|c| { let n = d.t(c.note); d.lines(12.5, Medium, n, w - 92.0) }).collect();
        let rows: Vec<f32> = notes.iter().map(|n| 53.0 + 17.0 * n.len().max(1) as f32).collect();
        let h = rows.iter().sum::<f32>() + 10.0;
        self.card(d, x, y, w, h);
        for (i, c) in self.checks.iter().enumerate() {
            let ry = y + 5.0 + rows[..i].iter().sum::<f32>();
            let (mark, color) = match c.level { Level::Ok => ("check", RED), Level::Warn => ("circle-alert", AMBER), Level::Fail => ("x", INK) };
            d.fill(x + 16.0, ry + 14.0, 42.0, 42.0, 15.0, rgba(BLUSH, 1.0));
            d.icon(c.icon, x + 27.0, ry + 25.0, 20.0, rgba(RED, 1.0));
            let t = d.t(c.title);
            let t = if t.is_empty() { c.title } else { t };
            let tw = d.text(x + 72.0, ry + 15.0, 16.0, Bold, rgba(INK, 1.0), t);
            d.end(x + w - 50.0, ry + 16.0, 14.0, Medium, rgba(MUTED, 1.0), &c.value, w - 134.0 - tw);
            d.fill(x + w - 40.0, ry + 14.0, 24.0, 24.0, 12.0, rgba(color, 1.0));
            d.icon(if mark == "circle-alert" { "info" } else { mark }, x + w - 35.0, ry + 19.0, 14.0, rgba(CREAM, 1.0));
            for (k, l) in notes[i].iter().enumerate() { d.fit(x + 72.0, ry + 39.0 + 17.0 * k as f32, 12.5, Medium, rgba(if c.level == Level::Ok { MUTED } else { color }, 1.0), l, w - 92.0); }
            if i + 1 < self.checks.len() { d.fill(x + 72.0, ry + rows[i] - 0.5, w - 88.0, 1.0, 0.0, rgba(TRACK, 1.0)); }
        }
        let any = |f: fn(&Check) -> bool| self.checks.iter().any(f);
        let (key, color) = if any(|c| c.level == Level::Fail) { ("verdict_bad", INK) } else if any(|c| c.note == "storage_min") { ("verdict_room", AMBER) } else { ("verdict_ok", RED) };
        let t = d.t(key);
        d.fill(x + 10.0, y + h + 21.0, 8.0, 8.0, 4.0, rgba(color, 1.0));
        d.fit(x + 26.0, y + h + 16.0, 14.0, Bold, rgba(color, 1.0), t, w - 34.0);
        y + h + 40.0
    }

    // ----- Home -----

    fn home(&mut self, d: &mut Draw) {
        let (x, w) = (16.0, self.w - 32.0);
        let mut y = self.top + 14.0 - self.scroll[0].y;
        d.logo(24.0, y + 2.0, 38.0, self.time);
        d.text(74.0, y + 3.0, 30.0, Black, rgba(INK, 1.0), "Harmou");
        y += 60.0;
        y = self.hero(d, x, y, w) + 26.0;
        let t = d.t("firmware");
        d.text(28.0, y, 15.0, Bold, rgba(INK, 1.0), t);
        y = self.firmware_card(d, y + 28.0, x, w) + 20.0;
        self.scroll[0].max = y + self.scroll[0].y - (self.h - self.bottom - BAR - 24.0);
    }

    /// The solid red card. Its liquid stands as high as the work is done.
    fn hero(&mut self, d: &mut Draw, x: f32, y: f32, w: f32) -> f32 {
        let (h, r) = (264.0, 36.0);
        d.shadow(x + 10.0, y + 18.0, w - 20.0, h - 14.0, r, 20.0, 0.20);
        d.fill(x, y, w, h, r, rgba(DEEP, 1.0));
        let level = self.level.x.clamp(0.0, 1.1);
        // Full or empty still shows a surface, so the card is never flat.
        d.liquid(x, y, w, h, r, 0.10 + 0.80 * level, 5.0 + 5.0 * self.swell.x, self.time, RED, rgba(0xBE3149, 0.6));
        let cream = |a| rgba(CREAM, a);
        d.fit(x + 24.0, y + 24.0, 27.0, Black, cream(1.0), "HarmonyOS 7", w - 48.0);
        d.fit(x + 24.0, y + 60.0, 14.0, Medium, cream(0.86), "Pura 70 Pro+ · 7.0.0.130 SP6", w - 48.0);
        let f = self.firmware;
        let status = d.t(f.title());
        if f.working() || matches!(f, Firmware::Downloading { .. }) {
            d.text(x + 22.0, y + 96.0, 62.0, Black, cream(1.0), &format!("{:.0}%", (f.level() * 100.0).floor()));
            let status = if let Firmware::Installing(_) = f { d.t("keep_open") } else { status };
            d.fit(x + 24.0, y + 166.0, 15.0, Bold, cream(1.0), status, w - 48.0);
        } else {
            d.fill(x + 24.0, y + 111.0, 10.0, 10.0, 5.0, cream(if f == Firmware::None { 0.45 } else { 1.0 }));
            d.fit(x + 44.0, y + 104.0, 20.0, Bold, cream(1.0), status, w - 68.0);
            let note = d.t(if let Firmware::Failed(why) = f { why } else { "no_boot" });
            d.para(x + 24.0, y + 136.0, 12.5, Medium, cream(0.86), note, w - 48.0);
        }
        let (bx, by, bw, bh) = (x + 20.0, y + h - 68.0, w - 40.0, 50.0);
        if f == Firmware::Installed {
            let t = d.t(if self.boot.as_ref().is_some_and(|b| b.title == "boot_title" && b.end.is_none()) { "open" } else { "start" });
            return { self.button(d, bx, by, bw, bh, Some("play"), t, Kind::Soft, Action::Tell(Event::Start)); y + h };
        }
        d.fill(bx, by, bw, bh, bh / 2.0, rgba(CREAM, 0.20));
        let t = d.t(if self.boot.as_ref().is_some_and(|b| b.title == "boot_title" && b.end.is_none()) { "open" } else { "start" });
        let tw = d.width(16.5, Bold, t).min(bw - 70.0);
        d.icon("play", bx + (bw - tw) / 2.0 - 14.0, by + 15.0, 20.0, cream(0.75));
        d.fit(bx + (bw - tw) / 2.0 + 14.0, by + 14.5, 16.5, Bold, cream(0.75), t, bw - 70.0);
        y + h
    }

    fn firmware_card(&mut self, d: &mut Draw, y: f32, x: f32, w: f32) -> f32 {
        let f = self.firmware;
        let h = if f == Firmware::None { 212.0 } else { 236.0 };
        self.card(d, x, y, w, h);
        let size = d.t("size");
        let source = d.t("source");
        for (i, (k, v)) in [(size, "7.12 GB"), (source, "update.dbankcdn.com")].into_iter().enumerate() {
            let ry = y + 88.0 + 26.0 * i as f32;
            let kw = d.text(x + 20.0, ry, 14.0, Medium, rgba(MUTED, 1.0), k);
            d.end(x + w - 20.0, ry, 14.0, Bold, rgba(INK, 1.0), v, w - 60.0 - kw);
        }
        d.fill(x + 18.0, y + 18.0, 50.0, 50.0, 18.0, rgba(RED, 1.0));
        d.icon("layers", x + 31.0, y + 31.0, 24.0, rgba(CREAM, 1.0));
        d.fit(x + 82.0, y + 20.0, 19.0, Black, rgba(INK, 1.0), "7.0.0.130 SP6", w - 100.0);
        d.fit(x + 82.0, y + 46.0, 13.0, Medium, rgba(MUTED, 1.0), "Pura 70 Pro+ · HBN-AL00", w - 100.0);
        if f != Firmware::None {
            let line = match f {
                Firmware::Downloading { done, total, .. } => d.t("of").replace("%1$s", &gb(done)).replace("%2$s", &gb(total)),
                Firmware::Failed(why) => d.t(why).into(),
                _ => d.t(f.title()).into(),
            };
            // A channel of liquid, as full as the card above.
            let full = self.level.x.clamp(0.0, 1.0);
            d.fill(x + 20.0, y + 144.0, w - 40.0, 8.0, 4.0, rgba(TRACK, 1.0));
            if full > 0.01 { d.fill(x + 20.0, y + 144.0, ((w - 40.0) * full).max(8.0), 8.0, 4.0, rgba(RED, 1.0)); }
            d.fit(x + 20.0, y + 158.0, 12.5, Medium, rgba(MUTED, 1.0), &line, w - 40.0);
        }
        let by = y + h - 60.0 + if f == Firmware::None { 0.0 } else { 6.0 };
        let half = (w - 46.0) / 2.0;
        let (left, right) = (x + 18.0, x + 28.0 + half);
        let (tell, go, cancel) = (Action::Tell, Kind::Primary, d.t("cancel"));
        match f {
            Firmware::None | Firmware::Failed(_) => {
                let (a, b) = (d.t("download_short"), d.t("import_short"));
                self.button(d, left, by, half, 44.0, Some("download"), a, go, tell(Event::Download));
                self.button(d, right, by, half, 44.0, Some("file-up"), b, Kind::Soft, tell(Event::Import));
            }
            Firmware::Ready => { let t = d.t("prepare"); self.button(d, left, by, w - 36.0, 44.0, Some("layers"), t, go, tell(Event::Prepare)); }
            Firmware::Downloading { .. } | Firmware::Checking(_) | Firmware::Installing(_) => self.button(d, left, by, w - 36.0, 44.0, Some("x"), cancel, Kind::Soft, tell(Event::Cancel)),
            Firmware::Installed => { let t = d.t("remove"); self.button(d, left, by, w - 36.0, 44.0, Some("trash-2"), t, Kind::Soft, Action::AskRemove); }
        }
        y + h
    }

    // ----- Start -----

    /// The red spreads from the finger until it fills the screen, and its liquid rises with the start.
    fn flood(&self, d: &mut Draw) {
        let k = self.flood.x.max(0.0);
        let (sx, sy) = self.source;
        let alpha = std::mem::replace(&mut d.alpha, 1.0);
        if k < 0.995 {
            let size = 2.0 * k * self.w.hypot(self.h);
            d.quads.push(Quad { rect: [(sx - size / 2.0) * d.s, (sy - size / 2.0) * d.s, size * d.s, size * d.s], color: rgba(DEEP, 1.0), params: [size * d.s, 0.0, 0.0, 0.0], ..Default::default() });
        } else {
            d.fill(0.0, 0.0, self.w, self.h, 0.0, rgba(DEEP, 1.0));
        }
        let up = ((k - 0.55) / 0.45).clamp(0.0, 1.0);
        if up > 0.0 {
            d.alpha = up;
            d.liquid(0.0, 0.0, self.w, self.h, 0.0, (0.06 + 0.98 * self.level.x) * up, 7.0 + 6.0 * self.swell.x, self.time, RED, rgba(0xBE3149, 0.6));
        }
        d.alpha = alpha;
    }

    fn boot(&mut self, d: &mut Draw) {
        let Some(b) = self.boot.clone() else { return };
        let (cx, w) = (self.w / 2.0, self.w - 64.0);
        let y = self.h * 0.30;
        let cream = |a| rgba(CREAM, a);
        // The mark breathes while there is work, like a drop that hangs.
        let breath = 1.0 + 0.02 * self.swell.x * (self.time * 1.3).sin();
        let (sw, sh) = (112.0 * breath, 112.0 / breath);
        d.ring(cx - 84.0, y - 28.0, 168.0, 5.0, self.level.x, cream(1.0));
        d.fill(cx - sw / 2.0, y + 56.0 - sh / 2.0, sw, sh, 36.0, cream(1.0));
        d.icon("harmou", cx - 29.0, y + 27.0, 58.0, rgba(RED, 1.0));
        let title = d.t(match b.end { Some(Err(())) => "boot_fail", _ => b.title });
        d.center(cx, y + 178.0, 25.0, Black, cream(1.0), title, w);
        let stage = d.t(if self.boot_stopping { "boot_stopping" }
            else if self.boot_waiting && b.level < 1.0 && b.end.is_none() { "boot_waiting" }
            else { b.stage });
        d.center(cx, y + 214.0, 15.5, Medium, cream(0.9), stage, w);
        if b.end.is_none() && !self.boot_stopping { d.center(cx, y + 246.0, 46.0, Black, cream(1.0), &format!("{:.0}%", (b.level * 100.0).floor()), w); }
        let lines = d.lines(12.5, Medium, &b.line, w);
        for (i, l) in lines.iter().take(4).enumerate() { d.center(cx, y + 316.0 + 18.0 * i as f32, 12.5, Medium, cream(0.75), l, w); }
        let by = self.h - self.bottom - 74.0;
        let close = d.t(if b.end.is_some() { "close" } else { "stop" });
        let half = (self.w - 44.0) / 2.0;
        let mut buttons = vec![
            (16.0, by, close, if b.end.is_some() { Action::Back } else if self.boot_stopping { Action::Nothing } else { Action::Tell(Event::StopBoot) }),
            (28.0 + half, by, d.t("share_logs"), Action::Tell(Event::ShareLogs)),
        ];
        if b.end.is_none() && b.title == "boot_title" {
            if b.shown && !self.boot_stopping { buttons.push((16.0, by - 66.0, d.t("open"), Action::Tell(Event::Enter))); }
            buttons.push((28.0 + half, by - 66.0, d.t("settings"), Action::Go(Screen::Main(2))));
        }
        for (x, by, label, a) in buttons {
            let p = self.pressing(a);
            d.fill(x - 2.0 * p, by + 2.5 * p, half + 4.0 * p, 54.0 - 5.0 * p, 27.0, cream(0.18 + 0.12 * p.clamp(0.0, 1.0)));
            if p > 0.01 { d.light((x, by, half, 54.0), 27.0, self.finger, 0xFFFFFF, 0.4 * p.min(1.0)); }
            d.center(x + half / 2.0, by + 17.0, 16.5, Bold, cream(1.0), label, half - 24.0);
            self.hit(x, by, half, 54.0, a);
        }
    }

    // ----- Device, Settings, Language -----

    fn device(&mut self, d: &mut Draw) {
        let (x, w) = (16.0, self.w - 32.0);
        let (t, s) = (d.t("device"), d.t("device_text"));
        let y = self.title(d, self.top + 18.0 - self.scroll[1].y, t, s);
        let end = self.check_list(d, y, x, w) + 8.0;
        let (again, room) = (d.t("recheck"), d.t("storage"));
        let half = (w - 12.0) / 2.0;
        self.button(d, x, end, half, 50.0, Some("refresh-cw"), again, Kind::Soft, Action::Tell(Event::Recheck));
        self.button(d, x + half + 12.0, end, half, 50.0, Some("hard-drive"), room, Kind::Soft, Action::Tell(Event::StorageSettings));
        self.scroll[1].max = end + 70.0 + self.scroll[1].y - (self.h - self.bottom - BAR - 24.0);
    }

    fn group(&mut self, d: &mut Draw, y: f32, title: &str, rows: &[(&'static str, &str, String, Action)]) -> f32 {
        let (x, w) = (16.0, self.w - 32.0);
        d.text(28.0, y, 14.0, Bold, rgba(MUTED, 1.0), title);
        let y = y + 26.0;
        self.card(d, x, y, w, rows.len() as f32 * 58.0);
        for (i, (icon, name, value, a)) in rows.iter().enumerate() {
            let ry = y + i as f32 * 58.0;
            let link = *a != Action::Nothing;
            let p = self.pressing(*a) * link as u8 as f32;
            if p > 0.01 {
                d.fill(x + 6.0, ry + 5.0, w - 12.0, 48.0, 22.0, rgba(BLUSH, 0.8 * p.min(1.0)));
                d.light((x + 6.0, ry + 5.0, w - 12.0, 48.0), 22.0, self.finger, 0xFFFFFF, 0.7 * p.min(1.0));
            }
            let c = rgba(if *a == Action::AskRemove { RED } else { INK }, 1.0);
            d.icon(icon, x + 20.0, ry + 18.0, 22.0, rgba(RED, 1.0));
            let right = x + w - if link { 42.0 } else { 20.0 };
            let vw = d.width(14.5, Medium, value).min(w * 0.5);
            d.fit(x + 56.0, ry + 18.5, 16.0, Medium, c, name, right - vw - x - 66.0);
            d.end(right, ry + 19.5, 14.5, Medium, rgba(MUTED, 1.0), value, w * 0.5);
            if link { d.icon("chevron-right", x + w - 38.0, ry + 19.0, 20.0, rgba(MUTED, 0.8)); self.hit(x, ry, w, 58.0, *a); }
            if i + 1 < rows.len() { d.fill(x + 56.0, ry + 57.5, w - 76.0, 1.0, 0.0, rgba(TRACK, 1.0)); }
        }
        y + rows.len() as f32 * 58.0 + 24.0
    }

    fn settings(&mut self, d: &mut Draw) {
        let t = d.t("settings");
        let y = self.top + 18.0 - self.scroll[2].y;
        d.text(24.0, y, 32.0, Black, rgba(INK, 1.0), t);
        let tell = Action::Tell;
        let free = self.free.map_or("—".into(), gb);
        let (name, model, room, language, title) = (d.t("version"), d.t("device"), d.t("storage_row"), d.t("language"), d.t("system"));
        let now = self.chosen.map_or(d.t("follow_phone"), Locale::name).to_owned();
        let y = self.group(d, y + 58.0, title, &[
            ("smartphone", model, "Pura 70 Pro+".into(), Action::Nothing),
            ("layers", name, "7.0.0.130 SP6".into(), Action::Nothing),
            ("hard-drive", room, free, tell(Event::StorageSettings)),
            ("languages", language, now, Action::Go(Screen::Language)),
        ]);
        let y = self.group(d, y, "GPU", &[
            ("monitor-smartphone", d.t("gpu_renderer"), "GPU".into(), Action::Go(Screen::Drivers)),
            ("cpu", d.t("gpu_driver"), d.t(self.graphics.selected.key()).into(), Action::Go(Screen::Drivers)),
            ("download", d.t("gpu_import"), d.t(if self.graphics.importing { "gpu_importing" } else if self.graphics.imported { "gpu_imported" } else { "gpu_none" }).into(), tell(Event::ImportDriver)),
        ]);
        if let Some(message) = self.graphics.message {
            d.fit(28.0, y - 15.0, 13.0, Medium, rgba(MUTED, 1.0), d.t(message), self.w - 56.0);
        }
        let y = self.group(d, y + if self.graphics.message.is_some() { 10.0 } else { 0.0 }, d.t("gpu_display"), &[
            ("monitor-smartphone", d.t("gpu_meter"), d.t(if self.graphics.meter { "gpu_on" } else { "gpu_off" }).into(), tell(Event::ToggleMeter)),
            ("refresh-cw", d.t("refresh_rate"), if self.graphics.rate == 0 { format!("{} ({} Hz)", d.t("gpu_auto"), self.graphics.hz()) } else { format!("{} Hz", self.graphics.hz()) }, tell(Event::NextRate)),
        ]);
        let (title, import, remove, state) = (d.t("firmware"), d.t("import"), d.t("remove"), d.t(self.firmware.title()));
        let mut rows = vec![("file-up", import, String::new(), tell(Event::Import))];
        if self.firmware != Firmware::None { rows.push(("trash-2", remove, state.into(), Action::AskRemove)); }
        let y = self.group(d, y, title, &rows);
        let (title, again, code, logs, test) = (d.t("help"), d.t("setup_again"), d.t("source_code"), d.t("share_logs"), d.t("harker_test"));
        let mut rows = vec![("scroll-text", logs, String::new(), tell(Event::ShareLogs))];
        if self.firmware == Firmware::Installed && !self.boot.as_ref().is_some_and(|b| b.title == "boot_title" && b.end.is_none()) { rows.insert(0, ("terminal", test, String::new(), tell(Event::TestHarker))); }
        rows.extend([
            ("refresh-cw", again, String::new(), Action::Go(Screen::Setup(0))),
            ("github", code, "GitHub".into(), tell(Event::Source)),
        ]);
        let y = self.group(d, y, title, &rows);
        let version = format!("Harmou {} · AGPL-3.0", self.version);
        d.center(self.w / 2.0, y, 12.5, Medium, rgba(MUTED, 1.0), &version, self.w);
        self.scroll[2].max = y + 34.0 + self.scroll[2].y - (self.h - self.bottom - BAR - 24.0);
    }

    fn drivers(&mut self, d: &mut Draw) {
        let y = self.top + 12.0 - self.scroll[6].y;
        self.button(d, 16.0, y, 110.0, 42.0, Some("chevron-left"), d.t("back"), Kind::Soft, Action::Back);
        d.text(24.0, y + 58.0, 30.0, Black, rgba(INK, 1.0), d.t("gpu_driver"));
        d.text(28.0, y + 109.0, 13.0, Bold, rgba(MUTED, 1.0), d.t("gpu_renderer"));
        let half = (self.w - 44.0) / 2.0;
        self.button(d, 16.0, y + 133.0, half, 42.0, None, "GPU", Kind::Primary, Action::Nothing);
        self.button(d, 28.0 + half, y + 133.0, half, 42.0, None, "CPU", Kind::Off, Action::Nothing);
        d.text(28.0, y + 188.0, 12.5, Medium, rgba(MUTED, 1.0), d.t("gpu_cpu_unavailable"));
        let rows: Vec<_> = Driver::ALL.into_iter().map(|driver| {
            let available = self.graphics.available(driver);
            let detail = if !available { "gpu_unavailable" }
                else if self.graphics.selected == driver { "gpu_selected" }
                else { "gpu_available" };
            ("cpu", d.t(driver.key()), d.t(detail).into(), if available { Action::Tell(Event::SelectDriver(driver)) } else { Action::Nothing })
        }).collect();
        let end = self.group(d, y + 215.0, d.t("gpu_driver"), &rows);
        for (index, line) in d.lines(14.0, Medium, d.t("gpu_system_note"), self.w - 56.0).iter().enumerate() {
            d.text(28.0, end + 18.0 * index as f32, 14.0, Medium, rgba(MUTED, 1.0), line);
        }
        self.scroll[6].max = end + 90.0 + self.scroll[6].y - (self.h - self.bottom);
    }

    fn language(&mut self, d: &mut Draw) {
        let (x, w) = (16.0, self.w - 32.0);
        let y = self.top + 12.0 - self.scroll[4].y;
        let (back, title, phone) = (d.t("back"), d.t("language"), d.t("follow_phone"));
        let bw = d.width(15.0, Bold, back) + 62.0;
        self.button(d, x, y, bw, 42.0, Some("chevron-left"), back, Kind::Soft, Action::Back);
        d.text(24.0, y + 58.0, 30.0, Black, rgba(INK, 1.0), title);
        let y = y + 112.0;
        let choices: Vec<_> = std::iter::once((None, phone)).chain(Locale::ALL.map(|l| (Some(l), l.name()))).collect();
        self.card(d, x, y, w, choices.len() as f32 * 56.0);
        for (i, (l, name)) in choices.iter().enumerate() {
            let (ry, a) = (y + i as f32 * 56.0, Action::Tell(Event::Language(*l)));
            let p = self.pressing(a).clamp(0.0, 1.0);
            if p > 0.01 { d.fill(x + 6.0, ry + 4.0, w - 12.0, 48.0, 22.0, rgba(BLUSH, 0.8 * p)); }
            let on = self.chosen == *l;
            d.text(x + 20.0, ry + 17.5, 16.0, if on { Bold } else { Medium }, rgba(if on { RED } else { INK }, 1.0), name);
            if on { d.fill(x + w - 44.0, ry + 16.0, 24.0, 24.0, 12.0, rgba(RED, 1.0)); d.icon("check", x + w - 39.0, ry + 21.0, 14.0, rgba(CREAM, 1.0)); }
            self.hit(x, ry, w, 56.0, a);
            if i + 1 < choices.len() { d.fill(x + 20.0, ry + 55.5, w - 40.0, 1.0, 0.0, rgba(TRACK, 1.0)); }
        }
        self.scroll[4].max = y + choices.len() as f32 * 56.0 + 24.0 + self.scroll[4].y - (self.h - self.bottom);
    }

    // ----- Above every page -----

    /// The tab bar. Its red drop stretches, parts and melts together again on the way to another tab.
    fn bar(&mut self, d: &mut Draw) {
        let w = (self.w - 48.0).min(360.0);
        let (x, y) = ((self.w - w) / 2.0, self.h - self.bottom - 10.0 - BAR);
        d.fade(y - 30.0, 50.0, rgba(PAPER, 0.0), rgba(PAPER, 0.92));
        d.fill(0.0, y + 20.0, self.w, self.h - y, 0.0, rgba(PAPER, 0.92));
        d.shadow(x, y + 7.0, w, BAR - 4.0, BAR / 2.0, 18.0, 0.13);
        d.fill(x, y, w, BAR, BAR / 2.0, rgba(CARD, 1.0));
        let slot = (w - 12.0) / 3.0;
        let (h, s) = (BAR - 12.0, d.s);
        // The head runs ahead with the spring; the tail follows and is smaller while they are apart.
        let head = self.tab.x.clamp(-0.06, 2.06);
        let tail = (self.tab.x - self.tab.v * 0.055).clamp(-0.06, 2.06);
        let apart = ((head - tail).abs() * 1.6).min(1.0);
        let at = |t: f32| (6.0 + slot * (t + 0.5)) * s;
        let (r1, r2) = (h / 2.0 * (1.0 - 0.12 * apart), h / 2.0 * (1.0 - 0.55 * apart));
        let flip = |v: f32| if d.rtl { w * s - v } else { v };
        let data = [flip(at(head)), r1 * s, flip(at(tail)), r2 * s];
        d.push(Quad { rect: d.px(x, y, w, BAR), data, color: rgba(RED, 1.0), params: [(slot - h) / 2.0 * s * (BAR / 2.0) / (h / 2.0), 5.0, 26.0 * s * apart.max(0.02), 0.0], ..Default::default() });
        for (i, (icon, key)) in [("house", "home"), ("smartphone", "device"), ("settings", "settings")].into_iter().enumerate() {
            let near = 1.0 - (self.tab.x - i as f32).abs().min(1.0);
            let (cx, a) = (x + 6.0 + slot * (i as f32 + 0.5), Action::Go(Screen::Main(i as u8)));
            let c = mix(MUTED, CREAM, near * 1.6 - 0.3);
            let dip = self.pressing(a) * 2.0;
            let t = d.t(key);
            d.icon(icon, cx - 11.0, y + 12.0 + dip, 22.0, c);
            d.center(cx, y + 37.0 + dip, 11.5, Bold, c, t, slot - 12.0);
            self.hit(x + 6.0 + slot * i as f32, y, slot, BAR, a);
        }
    }

    /// Work that goes on shows in a capsule on the other pages; a tap goes to it.
    fn status_capsule(&mut self, d: &mut Draw) {
        let k = self.capsule.x;
        if k < 0.01 { return; }
        let t = d.t(self.firmware.title());
        let percent = format!("{:.0}%", (self.firmware.level() * 100.0).floor());
        let (tw, pw) = (d.width(13.5, Bold, t).min(170.0), d.width(13.5, Black, &percent));
        let (a, h) = (Action::Go(Screen::Main(0)), 38.0);
        // It grows out of a drop at the top edge.
        let full = 46.0 + tw + 14.0 + pw + 16.0;
        let w = h + (full - h) * k + 5.0 * self.pressing(a);
        let (x, y) = (self.w - 16.0 - w, self.top + 16.0 - (1.0 - k) * 46.0);
        d.shadow(x, y + 5.0, w, h, h / 2.0, 12.0, 0.25 * k.min(1.0));
        d.fill(x, y, w, h, h / 2.0, rgba(RED, 1.0));
        d.ring(x + 10.0, y + 10.0, 18.0, 3.0, self.level.x, rgba(CREAM, 1.0));
        let show = ((k - 0.6) / 0.4).clamp(0.0, 1.0);
        d.fit(x + 38.0, y + 11.0, 13.5, Bold, rgba(CREAM, show), t, 170.0);
        d.text(x + w - 16.0 - pw, y + 11.0, 13.5, Black, rgba(CREAM, show), &percent);
        self.hit(x, y, w, h, a);
    }

    fn remove_sheet(&mut self, d: &mut Draw) {
        let k = self.sheet.x;
        d.fill(0.0, 0.0, self.w, self.h, 0.0, rgba(INK, 0.38 * k.min(1.0)));
        self.hit(0.0, 0.0, self.w, self.h, Action::CloseSheet);
        let (x, w) = (12.0, self.w - 24.0);
        let (title, body, no, yes) = (d.t("remove_q"), d.t("remove_t"), d.t("cancel"), d.t("remove_short"));
        let lines = d.lines(15.0, Medium, body, w - 48.0).len() as f32;
        let h = 72.0 + lines * 21.0 + 82.0;
        let y = self.h - (self.bottom + 12.0 + h) * k;
        d.fill(x, y, w, h, 34.0, rgba(CARD, 1.0));
        self.hit(x, y, w, h, Action::Nothing);
        d.fit(x + 24.0, y + 26.0, 21.0, Black, rgba(INK, 1.0), title, w - 48.0);
        d.para(x + 24.0, y + 62.0, 15.0, Medium, rgba(MUTED, 1.0), body, w - 48.0);
        let half = (w - 52.0) / 2.0;
        self.button(d, x + 20.0, y + h - 70.0, half, 50.0, None, no, Kind::Soft, Action::CloseSheet);
        self.button(d, x + 32.0 + half, y + h - 70.0, half, 50.0, None, yes, Kind::Primary, Action::Tell(Event::Remove));
    }
}

/// Each page's place in `Ui::scroll`.
fn slot(s: Screen) -> usize { match s { Screen::Main(n) => n.min(2) as usize, Screen::Setup(_) => 3, Screen::Language => 4, Screen::Boot => 5, Screen::Drivers => 6 } }

#[cfg(test)]
mod tests {
    use super::*;

    fn tap(ui: &mut Ui, a: Action) {
        let mut atlas = Atlas::new();
        for _ in 0..90 { ui.update(1.0 / 60.0); }
        ui.build(&mut atlas, 1.0);
        let h = ui.hits.iter().rfind(|h| h.a == a).unwrap_or_else(|| panic!("{a:?} is not on {:?}", ui.screen));
        let (x, y) = (h.x + h.w / 2.0, h.y + h.h / 2.0);
        ui.touch(1, 0, x, y);
        ui.touch(1, 2, x, y);
    }

    #[test]
    fn setup_leads_home_and_removing_asks_first() {
        for locale in [Locale::English, Locale::Arabic] {
            let mut ui = Ui::new(false);
            ui.phone = locale;
            tap(&mut ui, Action::Go(Screen::Setup(1)));
            tap(&mut ui, Action::Go(Screen::Setup(2)));
            tap(&mut ui, Action::Tell(Event::Download));
            tap(&mut ui, Action::Tell(Event::SetupDone));
            assert_eq!(ui.screen, Screen::Main(0));
            ui.firmware = Firmware::Installed;
            tap(&mut ui, Action::AskRemove);
            assert_eq!(ui.take_events(), [Event::Download, Event::SetupDone]);
            tap(&mut ui, Action::Tell(Event::Remove));
            assert_eq!(ui.take_events(), [Event::Remove]);
            assert!(!ui.back());
        }
    }

    #[test]
    fn a_still_screen_needs_no_frames() {
        let mut ui = Ui::new(true);
        ui.firmware = Firmware::Ready;
        for _ in 0..600 { ui.update(1.0 / 60.0); }
        assert!(!ui.update(1.0 / 60.0));
        ui.firmware = Firmware::Installing(0.5);
        for _ in 0..600 { ui.update(1.0 / 60.0); }
        assert!(ui.update(1.0 / 60.0));
        ui.motion = false;
        ui.update(1.0 / 60.0);
        assert!(!ui.update(1.0 / 60.0));
    }
}
