//! Interfaz grafica (egui): tarjetas con casillas, estado por colores y una barra de accion fija.
use crate::browser;
use crate::engine::{
    self, BackupInfo, BrowserPlan, BrowserState, CleanOpts, Ctx, DefState, Item, Plan, Row, Scan,
    St, StartupEntry,
};
use crate::out::{self, Event};
use crate::profile::{self, Profile};
use crate::sys;
use eframe::egui::{
    self, Align, Color32, CornerRadius, Frame, Layout, Margin, RichText, Stroke, Ui, Vec2,
};
use std::sync::mpsc::{self, Receiver};
use std::thread;

static SCAN_READY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

// ---------- Tema ----------

const BG: Color32 = Color32::from_rgb(13, 17, 23);
const PANEL: Color32 = Color32::from_rgb(19, 24, 31);
const CARD: Color32 = Color32::from_rgb(25, 31, 40);
const BORDER: Color32 = Color32::from_rgb(45, 52, 62);
const TEXT: Color32 = Color32::from_rgb(230, 237, 243);
const MUTED: Color32 = Color32::from_rgb(139, 148, 158);
const ACCENT: Color32 = Color32::from_rgb(47, 129, 247);
const OK: Color32 = Color32::from_rgb(63, 185, 80);
const WARN: Color32 = Color32::from_rgb(227, 160, 8);
const DANGER: Color32 = Color32::from_rgb(248, 81, 73);

fn apply_theme(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = CARD;
    v.window_stroke = Stroke::new(1.0, BORDER);
    v.extreme_bg_color = Color32::from_rgb(10, 13, 18);
    v.override_text_color = Some(TEXT);
    v.selection.bg_fill = ACCENT;
    v.hyperlink_color = ACCENT;
    let r = CornerRadius::same(8);
    for w in [
        &mut v.widgets.noninteractive,
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        w.corner_radius = r;
    }
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
    v.widgets.inactive.bg_fill = Color32::from_rgb(33, 40, 51);
    v.widgets.inactive.weak_bg_fill = Color32::from_rgb(33, 40, 51);
    v.widgets.hovered.bg_fill = Color32::from_rgb(44, 53, 66);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(44, 53, 66);
    // Siempre oscuro, aunque Windows use el modo claro: si no, los botones y textos
    // tomarian los colores del tema claro sobre mis fondos oscuros.
    ctx.set_theme(egui::ThemePreference::Dark);
    ctx.set_visuals_of(egui::Theme::Dark, v.clone());
    ctx.set_visuals_of(egui::Theme::Light, v);
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = Vec2::new(10.0, 8.0);
        s.spacing.button_padding = Vec2::new(14.0, 7.0);
        s.spacing.interact_size.y = 26.0;
    });
}

// ---------- Piezas visuales ----------

fn card(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(CARD)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(12)
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
    ui.add_space(4.0);
}

/// "1 cambio" / "2 cambios".
fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn chip(ui: &mut Ui, text: &str, color: Color32) {
    Frame::new()
        .fill(color.gamma_multiply(0.16))
        .corner_radius(9)
        .inner_margin(Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.label(RichText::new(text).color(color).size(11.5).strong());
        });
}

fn page_title(ui: &mut Ui, title: &str, subtitle: &str) {
    ui.add_space(2.0);
    ui.label(RichText::new(title).size(22.0).strong());
    ui.label(RichText::new(subtitle).color(MUTED));
    ui.add_space(8.0);
}

fn accent_button(text: &str) -> egui::Button<'static> {
    egui::Button::new(
        RichText::new(text)
            .color(Color32::WHITE)
            .strong()
            .size(14.5),
    )
    .fill(ACCENT)
    .corner_radius(9)
    .min_size(Vec2::new(0.0, 34.0))
}

fn nav_item(ui: &mut Ui, text: &str, active: bool, badge: usize) -> egui::Response {
    let (rect, resp) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 36.0), egui::Sense::click());
    let bg = if active {
        ACCENT.gamma_multiply(0.20)
    } else if resp.hovered() {
        Color32::from_rgb(33, 40, 51)
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, 8, bg);
    if active {
        let bar = egui::Rect::from_min_size(rect.min + Vec2::new(0.0, 8.0), Vec2::new(3.0, 20.0));
        ui.painter().rect_filled(bar, 2, ACCENT);
    }
    ui.painter().text(
        rect.left_center() + Vec2::new(14.0, 0.0),
        egui::Align2::LEFT_CENTER,
        text,
        egui::FontId::proportional(14.5),
        if active {
            TEXT
        } else {
            Color32::from_rgb(190, 198, 207)
        },
    );
    if badge > 0 {
        let c = rect.right_center() - Vec2::new(18.0, 0.0);
        ui.painter().circle_filled(c, 10.0, ACCENT);
        ui.painter().text(
            c,
            egui::Align2::CENTER_CENTER,
            badge.to_string(),
            egui::FontId::proportional(11.5),
            Color32::WHITE,
        );
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn select_all_links(ui: &mut Ui, sel: &mut [bool], enabled: &[bool]) {
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        if ui.small_button("Ninguno").clicked() {
            sel.iter_mut().for_each(|s| *s = false);
        }
        if ui.small_button("Todos").clicked() {
            for (s, e) in sel.iter_mut().zip(enabled) {
                *s = *e;
            }
        }
    });
}

/// Plan de ejecucion a partir de lo escaneado y las casillas marcadas.
fn plan_from(scan: &Scan, s: &Sel) -> Plan {
    fn on<'a, T>(items: &'a [T], sel: &'a [bool]) -> impl Iterator<Item = &'a T> {
        items.iter().zip(sel).filter(|(_, on)| **on).map(|(i, _)| i)
    }
    let mut plan = Plan {
        restore_point: false,
        rows2: on(&scan.p2, &s.p2)
            .filter(|r| r.st == St::Pending)
            .cloned()
            .collect(),
        startup: on(&scan.startup, &s.startup)
            .filter(|e| !e.off)
            .cloned()
            .collect(),
        rows4: on(&scan.p4, &s.p4)
            .filter(|r| r.st == St::Pending)
            .cloned()
            .collect(),
        appx: on(&scan.appx, &s.appx).cloned().collect(),
        defender: on(&scan.defender, &s.defender)
            .filter(|d| d.1 == DefState::Pending)
            .map(|d| d.0.clone())
            .collect(),
        wsl_gb: s.wsl.then_some(s.wsl_gb),
        clean: s.clean.iter().any(|c| *c).then_some(CleanOpts {
            temp: s.clean[0],
            dism: s.clean[1],
            trim: s.clean[2],
        }),
        browsers: scan
            .browsers
            .iter()
            .zip(&s.browsers)
            .filter_map(|(b, sel)| BrowserPlan::select(b, &sel.rows, &sel.flags, s.close_browsers))
            .collect(),
        power: s.power && scan.power.as_ref().is_some_and(|p| !p.is_ultimate()),
    };
    // El punto de restauracion necesita administrador: sin el se omite.
    plan.restore_point = s.restore && scan.admin && !plan.is_empty();
    plan
}

// ---------- Estado ----------

#[derive(PartialEq, Clone, Copy, Debug)]
enum Tab {
    Resumen,
    Privacidad,
    Inicio,
    Interfaz,
    Navegadores,
    Limpieza,
    Defender,
    Wsl,
    Respaldos,
}

const TABS: &[(Tab, &str)] = &[
    (Tab::Resumen, "Resumen"),
    (Tab::Privacidad, "Privacidad y servicios"),
    (Tab::Inicio, "Inicio y apps"),
    (Tab::Interfaz, "Interfaz y rendimiento"),
    (Tab::Navegadores, "Navegadores"),
    (Tab::Limpieza, "Limpieza de disco"),
    (Tab::Defender, "Defender"),
    (Tab::Wsl, "WSL / Docker"),
    (Tab::Respaldos, "Respaldos"),
];

/// Casillas marcadas, en paralelo a lo que devolvio el escaneo.
#[derive(Default, Clone)]
struct Sel {
    p2: Vec<bool>,
    p4: Vec<bool>,
    startup: Vec<bool>,
    appx: Vec<bool>,
    defender: Vec<bool>,
    wsl: bool,
    wsl_gb: u32,
    clean: [bool; 3],
    restore: bool,
    browsers: Vec<BrowserSel>,
    close_browsers: bool,
    power: bool,
}

#[derive(Default, Clone)]
struct BrowserSel {
    rows: Vec<bool>,
    flags: Vec<bool>,
}

impl BrowserSel {
    fn recommended(b: &BrowserState) -> BrowserSel {
        let (rows, flags) = engine::recommended_browser(b);
        BrowserSel { rows, flags }
    }
}

impl Sel {
    /// Seleccion recomendada: todo lo reversible que falta. Lo que no se puede deshacer, desmarcado.
    fn recommended(scan: &Scan, ram_gb: u32) -> Sel {
        Sel {
            p2: scan.p2.iter().map(|r| r.st == St::Pending).collect(),
            p4: scan.p4.iter().map(|r| r.st == St::Pending).collect(),
            startup: scan.startup.iter().map(|e| !e.off).collect(),
            appx: vec![false; scan.appx.len()],
            defender: scan
                .defender
                .iter()
                .map(|d| d.1 == DefState::Pending)
                .collect(),
            wsl: false,
            wsl_gb: (ram_gb / 2).max(2),
            clean: [false; 3],
            restore: true,
            browsers: scan.browsers.iter().map(BrowserSel::recommended).collect(),
            close_browsers: false,
            // Gasta mas energia: lo decide el usuario.
            power: false,
        }
    }

    fn all_pending(scan: &Scan, ram_gb: u32) -> Sel {
        let mut s = Sel::recommended(scan, ram_gb);
        s.appx = vec![true; scan.appx.len()];
        s.clean = [true; 3];
        for b in &mut s.browsers {
            b.rows.iter_mut().for_each(|x| *x = true);
            b.flags.iter_mut().for_each(|x| *x = true);
        }
        s.power = true;
        s
    }

    fn none(&self) -> Sel {
        Sel {
            p2: vec![false; self.p2.len()],
            p4: vec![false; self.p4.len()],
            startup: vec![false; self.startup.len()],
            appx: vec![false; self.appx.len()],
            defender: vec![false; self.defender.len()],
            wsl: false,
            wsl_gb: self.wsl_gb,
            clean: [false; 3],
            restore: self.restore,
            browsers: self
                .browsers
                .iter()
                .map(|b| BrowserSel {
                    rows: vec![false; b.rows.len()],
                    flags: vec![false; b.flags.len()],
                })
                .collect(),
            close_browsers: self.close_browsers,
            power: false,
        }
    }
}

enum Job {
    Idle,
    Scanning(Receiver<Scan>),
    Running { rx: Receiver<Event>, what: String },
}

struct Summary {
    failures: usize,
    what: String,
}

enum Confirm {
    Apply(Box<Plan>),
    Revert(usize),
}

pub struct App {
    ctx: egui::Context,
    profile_id: String,
    profile: Profile,
    extra_def: Vec<String>,
    scan: Option<Scan>,
    sel: Sel,
    tab: Tab,
    job: Job,
    log: Vec<String>,
    show_log: bool,
    progress: (usize, usize),
    summary: Option<Summary>,
    confirm: Option<Confirm>,
    backups: Vec<BackupInfo>,
    notice: Option<String>,
    def_input: String,
    ram_gb: u32,
}

impl App {
    fn new(ctx: egui::Context) -> App {
        let profile = profile::load(None).expect("perfil incluido");
        let tab = std::env::var("WINLITE_TAB")
            .ok()
            .and_then(|t| t.parse::<usize>().ok())
            .and_then(|i| TABS.get(i))
            .map(|t| t.0)
            .unwrap_or(Tab::Resumen);
        let mut app = App {
            ctx,
            profile_id: "default".into(),
            profile,
            extra_def: vec![],
            scan: None,
            sel: Sel::default(),
            tab,
            job: Job::Idle,
            log: vec![],
            show_log: false,
            progress: (0, 0),
            summary: None,
            confirm: None,
            backups: vec![],
            notice: None,
            def_input: String::new(),
            ram_gb: sys::total_ram_gb(),
        };
        app.start_scan();
        schedule_screenshot(&app.ctx);
        app
    }

    fn admin(&self) -> bool {
        sys::is_admin()
    }

    fn busy(&self) -> bool {
        !matches!(self.job, Job::Idle)
    }

    fn start_scan(&mut self) {
        let (tx, rx) = mpsc::channel();
        let (p, extra) = (self.profile.clone(), self.extra_def.clone());
        let ctx = self.ctx.clone();
        thread::spawn(move || {
            let _ = tx.send(engine::scan(&p, &extra));
            ctx.request_repaint();
        });
        self.job = Job::Scanning(rx);
    }

    /// Lanza un trabajo en segundo plano; todo lo que cuente el motor llega al registro.
    fn start_job(
        &mut self,
        what: &str,
        total: usize,
        work: impl FnOnce() -> usize + Send + 'static,
    ) {
        let (tx, rx) = mpsc::channel();
        let ctx = self.ctx.clone();
        thread::spawn(move || {
            out::set_sink(Some(tx.clone()));
            let failures = work();
            out::set_sink(None);
            let _ = tx.send(Event::Done(failures));
            ctx.request_repaint();
        });
        self.log.clear();
        self.progress = (0, total);
        self.show_log = true;
        self.summary = None;
        self.job = Job::Running {
            rx,
            what: what.to_string(),
        };
    }

    fn start_apply(&mut self, plan: Plan) {
        let profile = self.profile.clone();
        let total = plan.steps();
        self.start_job("Cambios aplicados", total, move || {
            let mut ctx = Ctx::new(profile, false, true);
            engine::run_plan(&mut ctx, &plan);
            ctx.failures
        });
    }

    fn start_revert(&mut self, path: std::path::PathBuf) {
        self.start_job("Respaldo revertido", 0, move || {
            match engine::revert(&path.to_string_lossy()) {
                Ok(_) => 0,
                Err(e) => {
                    crate::say!("ERROR: {e:#}");
                    1
                }
            }
        });
    }

    fn poll(&mut self) {
        match std::mem::replace(&mut self.job, Job::Idle) {
            Job::Scanning(rx) => match rx.try_recv() {
                Ok(scan) => {
                    self.sel = Sel::recommended(&scan, self.ram_gb);
                    self.scan = Some(scan);
                    SCAN_READY.store(true, std::sync::atomic::Ordering::Relaxed);
                    self.backups = engine::list_backups();
                    self.apply_preview();
                }
                Err(mpsc::TryRecvError::Empty) => self.job = Job::Scanning(rx),
                Err(_) => self.notice = Some("No se pudo leer el estado del sistema.".into()),
            },
            Job::Running { rx, what } => {
                let mut done = None;
                while let Ok(ev) = rx.try_recv() {
                    match ev {
                        Event::Log(l) => self.log.push(l),
                        Event::Step => self.progress.0 += 1,
                        Event::Done(f) => done = Some(f),
                    }
                }
                match done {
                    Some(failures) => {
                        self.summary = Some(Summary { failures, what });
                        self.start_scan();
                    }
                    None => self.job = Job::Running { rx, what },
                }
            }
            Job::Idle => {}
        }
        if self.busy() {
            self.ctx
                .request_repaint_after(std::time::Duration::from_millis(120));
        }
    }

    /// Solo desarrollo: `WINLITE_PREVIEW=confirm|running|backups` muestra un estado con datos de ejemplo.
    fn apply_preview(&mut self) {
        let Ok(mode) = std::env::var("WINLITE_PREVIEW") else {
            return;
        };
        match mode.as_str() {
            "confirm" => {
                self.confirm = Some(Confirm::Apply(Box::new(Plan {
                    restore_point: true,
                    appx: vec![("MSTeams".into(), "MSTeams_1".into())],
                    defender: vec!["D:\\Unity".into()],
                    wsl_gb: Some(8),
                    clean: Some(CleanOpts::ALL),
                    browsers: self.build_plan().browsers,
                    power: true,
                    ..Plan::default()
                })));
            }
            "running" => {
                let (_tx, rx) = mpsc::channel();
                std::mem::forget(_tx);
                self.job = Job::Running {
                    rx,
                    what: "Cambios aplicados".into(),
                };
                self.progress = (7, 12);
                self.show_log = true;
                self.log = vec![
                    "===== Privacidad, servicios y tareas =====".into(),
                    "OK: Telemetria al nivel minimo (0)".into(),
                    "OK: Servicio DiagTrack: Telemetria".into(),
                    "FALLO: Servicio Fax -> acceso denegado".into(),
                    "Respaldo guardado: backups\\backup_fase2_1.json".into(),
                ];
            }
            "backups" => {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                self.backups = vec![
                    BackupInfo {
                        path: "backups\\backup_fase4_1.json".into(),
                        tag: "fase4".into(),
                        stamp: now - 3 * 3600,
                        labels: vec!["HKCU\\Software\\Microsoft\\GameBar : AutoGameModeEnabled".into()],
                        needs_admin: false,
                    },
                    BackupInfo {
                        path: "backups\\backup_fase2_1.json".into(),
                        tag: "fase2".into(),
                        stamp: now - 2 * 86400,
                        labels: vec!["Servicio DiagTrack".into(), "Tarea \\Microsoft\\Windows\\Customer Experience Improvement Program\\UsbCeip".into()],
                        needs_admin: true,
                    },
                ];
            }
            _ => {}
        }
    }

    fn set_profile(&mut self, id: &str) {
        match profile::load(Some(id)) {
            Ok(p) => {
                self.profile = p;
                self.profile_id = id.to_string();
                self.notice = None;
                self.start_scan();
            }
            Err(e) => self.notice = Some(format!("{e:#}")),
        }
    }

    /// Lo que se aplicaria con las casillas actuales.
    fn build_plan(&self) -> Plan {
        match &self.scan {
            Some(scan) => plan_from(scan, &self.sel),
            None => Plan::default(),
        }
    }

    /// Cambios marcados en cada seccion (para las insignias del menu).
    fn tab_count(&self, tab: Tab) -> usize {
        let p = self.build_plan();
        match tab {
            Tab::Privacidad => p.rows2.len(),
            Tab::Inicio => p.startup.len() + p.appx.len(),
            Tab::Interfaz => p.rows4.len() + p.power as usize,
            Tab::Navegadores => p.browsers.iter().map(|b| b.steps()).sum(),
            Tab::Limpieza => p.clean.map(|c| c.count()).unwrap_or(0),
            Tab::Defender => p.defender.len(),
            Tab::Wsl => p.wsl_gb.is_some() as usize,
            _ => 0,
        }
    }

    // ---------- Pantallas ----------

    fn rows_section(&mut self, ui: &mut Ui, title: &str, phase: u8, keep: fn(&Item) -> bool) {
        let Some(scan) = &self.scan else { return };
        let (rows, sel) = if phase == 2 {
            (&scan.p2, &mut self.sel.p2)
        } else {
            (&scan.p4, &mut self.sel.p4)
        };
        let idx: Vec<usize> = (0..rows.len()).filter(|i| keep(&rows[*i].item)).collect();
        if idx.is_empty() {
            return;
        }
        let pending = idx.iter().filter(|i| rows[**i].st == St::Pending).count();
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(title).strong().size(15.0));
                chip(
                    ui,
                    &format!(
                        "{pending} {}",
                        if pending == 1 {
                            "pendiente"
                        } else {
                            "pendientes"
                        }
                    ),
                    if pending > 0 { WARN } else { OK },
                );
                let enabled: Vec<bool> = idx.iter().map(|i| rows[*i].st == St::Pending).collect();
                let mut sub: Vec<bool> = idx.iter().map(|i| sel[*i]).collect();
                select_all_links(ui, &mut sub, &enabled);
                for (k, i) in idx.iter().enumerate() {
                    sel[*i] = sub[k] && enabled[k];
                }
            });
            ui.add_space(4.0);
            for i in idx {
                row_ui(ui, &rows[i], &mut sel[i]);
            }
        });
    }

    fn page_navegadores(&mut self, ui: &mut Ui) {
        page_title(
            ui,
            "Navegadores",
            "Chrome y otros navegadores Chromium: menos consumo, sin IA ni telemetría. Todo se puede revertir.",
        );
        let busy = self.busy();
        let Some(scan) = &self.scan else { return };
        if scan.browsers.is_empty() {
            card(ui, |ui| {
                ui.label(
                    RichText::new("No se encontraron navegadores basados en Chromium.")
                        .color(MUTED),
                );
            });
            return;
        }
        let admin = scan.admin;
        let mut one_click = false;
        card(ui, |ui| {
            ui.label(RichText::new("Un solo clic").strong().size(15.0));
            ui.label(
                RichText::new(
                    "Aplica lo recomendado a todos los navegadores detectados. Lo que tiene contrapartidas se queda sin tocar.",
                )
                .color(MUTED),
            );
            ui.add_space(4.0);
            let r = ui.add_enabled(admin && !busy, accent_button("Optimizar navegadores"));
            if !admin {
                r.on_disabled_hover_text("Necesita permisos de administrador");
            } else if r.clicked() {
                one_click = true;
            }
            ui.label(
                RichText::new(
                    "Después el navegador indicará que lo administra tu organización: es normal, son las directivas que se acaban de poner.",
                )
                .color(MUTED)
                .size(12.0),
            );
        });
        for (b, sel) in scan.browsers.iter().zip(self.sel.browsers.iter_mut()) {
            browser_ui(ui, b, sel);
        }
        if one_click {
            self.sel.browsers = scan.browsers.iter().map(BrowserSel::recommended).collect();
            let all = plan_from(scan, &self.sel);
            let plan = Plan {
                restore_point: self.sel.restore && !all.browsers.is_empty(),
                browsers: all.browsers,
                ..Plan::default()
            };
            if plan.is_empty() {
                self.notice = Some("Los navegadores ya tienen todo lo recomendado.".into());
            } else {
                self.confirm = Some(Confirm::Apply(Box::new(plan)));
            }
        }
    }

    fn power_card(&mut self, ui: &mut Ui) {
        let Some(state) = self.scan.as_ref().and_then(|s| s.power.as_ref()) else {
            return;
        };
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Plan de energía").strong().size(15.0));
                chip(ui, "reversible", OK);
                chip(ui, &format!("actual: {}", state.active.name), ACCENT);
            });
            ui.add_space(4.0);
            let on = state.is_ultimate();
            let mut v = on || self.sel.power;
            ui.add_enabled(
                !on,
                egui::Checkbox::new(
                    &mut v,
                    "Activar «Máximo rendimiento» (plan oculto de Windows)",
                ),
            );
            if !on {
                self.sel.power = v;
            }
            ui.label(
                RichText::new(if state.battery {
                    "Este equipo tiene batería: con este plan durará menos y se calentará más."
                } else {
                    "Evita que la CPU y los discos bajen a reposo: más respuesta a cambio de más consumo."
                })
                .color(if state.battery { WARN } else { MUTED })
                .size(12.0),
            );
        });
    }

    fn page_resumen(&mut self, ui: &mut Ui) {
        page_title(
            ui,
            "Resumen",
            "Revisa el estado de tu Windows, marca lo que quieres y pulsa Aplicar.",
        );
        let Some(scan) = &self.scan else {
            ui.add_space(30.0);
            ui.vertical_centered(|ui| {
                ui.spinner();
                ui.label(RichText::new("Revisando el sistema...").color(MUTED));
            });
            return;
        };
        let count = |rows: &[Row]| {
            let total = rows.iter().filter(|r| r.st != St::Missing).count();
            let done = rows.iter().filter(|r| r.st == St::Applied).count();
            (done, total)
        };
        let startup = (
            scan.startup.iter().filter(|e| e.off).count(),
            scan.startup.len(),
        );
        let cards: Vec<(&str, Tab, (usize, usize), &str)> = vec![
            (
                "Privacidad y servicios",
                Tab::Privacidad,
                count(&scan.p2),
                "ajustes aplicados",
            ),
            (
                "Interfaz y rendimiento",
                Tab::Interfaz,
                count(&scan.p4),
                "ajustes aplicados",
            ),
            ("Programas de inicio", Tab::Inicio, startup, "desactivados"),
        ];
        let mut go = None;
        ui.columns(3, |cols| {
            for (col, (name, tab, (done, total), what)) in cols.iter_mut().zip(cards) {
                card(col, |ui| {
                    ui.label(RichText::new(name).strong());
                    let frac = if total == 0 {
                        1.0
                    } else {
                        done as f32 / total as f32
                    };
                    ui.label(
                        RichText::new(format!("{done}/{total}"))
                            .size(30.0)
                            .strong()
                            .color(if done == total { OK } else { TEXT }),
                    );
                    ui.add(
                        egui::ProgressBar::new(frac)
                            .fill(if done == total { OK } else { ACCENT })
                            .desired_height(8.0),
                    );
                    ui.label(RichText::new(what).color(MUTED).size(12.0));
                    if ui.link("Ver detalle").clicked() {
                        go = Some(tab);
                    }
                });
            }
        });
        if let Some(t) = go {
            self.tab = t;
        }

        card(ui, |ui| {
            ui.label(RichText::new("Selección rápida").strong().size(15.0));
            ui.label(
                RichText::new(
                    "La recomendada marca todo lo reversible que falta y deja sin marcar lo que no se puede deshacer.",
                )
                .color(MUTED),
            );
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                if ui.button("Recomendada").clicked() {
                    if let Some(scan) = &self.scan {
                        self.sel = Sel::recommended(scan, self.ram_gb);
                    }
                }
                if ui.button("Marcar todo (incluye lo irreversible)").clicked() {
                    if let Some(scan) = &self.scan {
                        self.sel = Sel::all_pending(scan, self.ram_gb);
                    }
                }
                if ui.button("Quitar selección").clicked() {
                    self.sel = self.sel.none();
                }
            });
            ui.add_space(4.0);
            let admin = self.scan.as_ref().map(|s| s.admin).unwrap_or(false);
            ui.add_enabled(
                admin,
                egui::Checkbox::new(
                    &mut self.sel.restore,
                    if admin {
                        "Crear un punto de restauración antes de aplicar (recomendado)"
                    } else {
                        "Punto de restauración previo (requiere administrador)"
                    },
                ),
            );
        });

        card(ui, |ui| {
            ui.label(RichText::new("Perfil").strong().size(15.0));
            ui.label(RichText::new(&self.profile.description).color(MUTED));
            ui.add_space(4.0);
            let mut chosen: Option<String> = None;
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("perfil")
                    .selected_text(self.profile.name.clone())
                    .show_ui(ui, |ui| {
                        for id in ["default", "nitro5"] {
                            if ui.selectable_label(self.profile_id == id, id).clicked() {
                                chosen = Some(id.to_string());
                            }
                        }
                    });
                if ui.button("Abrir perfil .toml...").clicked() {
                    if let Some(f) = rfd::FileDialog::new()
                        .add_filter("Perfil TOML", &["toml"])
                        .pick_file()
                    {
                        chosen = Some(f.to_string_lossy().to_string());
                    }
                }
            });
            if !self.profile.startup.keep.is_empty() {
                ui.label(
                    RichText::new(format!(
                        "Se conservan en el inicio: {}",
                        self.profile.startup.keep.join(", ")
                    ))
                    .color(MUTED),
                );
            }
            if let Some(id) = chosen {
                self.set_profile(&id);
            }
        });
    }

    fn page_inicio(&mut self, ui: &mut Ui) {
        page_title(
            ui,
            "Inicio y apps",
            "Programas que arrancan con Windows y apps de Microsoft que sobran.",
        );
        let Some(scan) = &self.scan else { return };
        let keep = self.profile.startup.keep.clone();
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Programas de inicio").strong().size(15.0));
                chip(ui, "reversible", OK);
                let enabled: Vec<bool> = scan.startup.iter().map(|e| !e.off).collect();
                select_all_links(ui, &mut self.sel.startup, &enabled);
            });
            if !keep.is_empty() {
                ui.label(RichText::new(format!("Se conservan: {}", keep.join(", "))).color(MUTED));
            }
            ui.add_space(4.0);
            if scan.startup.is_empty() {
                ui.label(
                    RichText::new("No hay programas de inicio en las claves Run.").color(MUTED),
                );
            }
            for (e, on) in scan.startup.iter().zip(self.sel.startup.iter_mut()) {
                startup_ui(ui, e, on);
            }
        });
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Apps de Microsoft a quitar")
                        .strong()
                        .size(15.0),
                );
                chip(ui, "no se revierte", DANGER);
                let enabled = vec![true; scan.appx.len()];
                select_all_links(ui, &mut self.sel.appx, &enabled);
            });
            if !scan.admin {
                ui.label(
                    RichText::new("Sin administrador solo se ven las apps de tu usuario.")
                        .color(WARN),
                );
            }
            if let Some(e) = &scan.appx_error {
                ui.label(RichText::new(format!("No se pudo consultar: {e}")).color(DANGER));
            }
            if scan.appx.is_empty() && scan.appx_error.is_none() {
                ui.label(RichText::new("No hay apps de la lista instaladas.").color(MUTED));
            }
            ui.add_space(4.0);
            for ((name, _), on) in scan.appx.iter().zip(self.sel.appx.iter_mut()) {
                ui.checkbox(on, name.as_str());
            }
        });
    }

    fn page_limpieza(&mut self, ui: &mut Ui) {
        page_title(
            ui,
            "Limpieza de disco",
            "Libera espacio. Estas acciones no se pueden deshacer.",
        );
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Qué limpiar").strong().size(15.0));
                chip(ui, "no se revierte", DANGER);
            });
            ui.add_space(4.0);
            let items = [
                (
                    "Archivos temporales",
                    "Carpeta TEMP del usuario y C:\\Windows\\Temp. Se omiten los que estén en uso.",
                ),
                (
                    "Componentes de Windows (DISM)",
                    "StartComponentCleanup: puede tardar varios minutos.",
                ),
                ("Optimizar SSD (TRIM)", "Envía TRIM a los discos fijos."),
            ];
            for (i, (t, d)) in items.iter().enumerate() {
                ui.checkbox(&mut self.sel.clean[i], RichText::new(*t).strong());
                ui.label(RichText::new(*d).color(MUTED).size(12.0));
                ui.add_space(4.0);
            }
        });
    }

    fn page_defender(&mut self, ui: &mut Ui) {
        page_title(
            ui,
            "Exclusiones de Defender",
            "Carpetas de confianza que dejan de escanearse (p. ej. proyectos de Unity o Steam).",
        );
        let admin = self.scan.as_ref().map(|s| s.admin).unwrap_or(true);
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Carpetas").strong().size(15.0));
                chip(ui, "reversible", OK);
            });
            if !admin {
                ui.label(
                    RichText::new(
                        "Sin administrador no se puede leer qué carpetas ya están excluidas.",
                    )
                    .color(WARN),
                );
            }
            ui.add_space(4.0);
            if let Some(scan) = &self.scan {
                if scan.defender.is_empty() {
                    ui.label(RichText::new("Aún no hay carpetas. Añade una abajo.").color(MUTED));
                }
                for ((path, st), on) in scan.defender.iter().zip(self.sel.defender.iter_mut()) {
                    ui.horizontal(|ui| {
                        let enabled = *st == DefState::Pending;
                        let mut v = if enabled { *on } else { *st == DefState::Done };
                        ui.add_enabled(enabled, egui::Checkbox::new(&mut v, path.as_str()));
                        if enabled {
                            *on = v;
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| match st {
                            DefState::Done => chip(ui, "ya excluida", OK),
                            DefState::Pending => chip(ui, "pendiente", WARN),
                            DefState::Missing => chip(ui, "no existe", MUTED),
                        });
                    });
                }
            }
        });
        card(ui, |ui| {
            ui.label(RichText::new("Añadir carpeta").strong());
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.def_input)
                        .hint_text("D:\\Unity")
                        .desired_width(380.0),
                );
                if ui.button("Examinar...").clicked() {
                    if let Some(f) = rfd::FileDialog::new().pick_folder() {
                        self.def_input = f.to_string_lossy().to_string();
                    }
                }
                let ok = !self.def_input.trim().is_empty();
                if ui.add_enabled(ok, egui::Button::new("Añadir")).clicked() {
                    let p = self.def_input.trim().to_string();
                    if !self.extra_def.iter().any(|e| e.eq_ignore_ascii_case(&p)) {
                        self.extra_def.push(p.clone());
                    }
                    if let Some(scan) = &mut self.scan {
                        if !scan.defender.iter().any(|d| d.0.eq_ignore_ascii_case(&p)) {
                            let st = engine::defender_status(std::slice::from_ref(&p));
                            self.sel.defender.push(st[0].1 == DefState::Pending);
                            scan.defender.extend(st);
                        }
                    }
                    self.def_input.clear();
                }
            });
        });
    }

    fn page_wsl(&mut self, ui: &mut Ui) {
        page_title(
            ui,
            "Límite de RAM para WSL2 / Docker",
            "Evita que WSL se quede con toda la memoria. Se guarda en .wslconfig.",
        );
        let current = self.scan.as_ref().and_then(|s| s.wsl_memory.clone());
        let max = self.ram_gb.max(2);
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Límite de memoria").strong().size(15.0));
                chip(ui, "reversible", OK);
                match &current {
                    Some(c) => chip(ui, &format!("actual: {c}"), ACCENT),
                    None => chip(ui, "sin límite", MUTED),
                };
            });
            ui.add_space(4.0);
            ui.checkbox(&mut self.sel.wsl, "Limitar la memoria de WSL2");
            ui.add_enabled_ui(self.sel.wsl, |ui| {
                ui.add(
                    egui::Slider::new(&mut self.sel.wsl_gb, 1..=max)
                        .suffix(" GB")
                        .text("memoria"),
                );
            });
            ui.label(
                RichText::new(format!(
                    "Tu equipo tiene {} GB. Una buena base es la mitad. Después ejecuta «wsl --shutdown».",
                    self.ram_gb
                ))
                .color(MUTED),
            );
        });
    }

    fn page_respaldos(&mut self, ui: &mut Ui) {
        page_title(
            ui,
            "Respaldos",
            "Cada fase guarda lo que cambió. Revertir devuelve los valores anteriores.",
        );
        let admin = self.admin();
        if self.backups.is_empty() {
            card(ui, |ui| {
                ui.label(RichText::new("Todavía no hay respaldos.").color(MUTED));
            });
        }
        let busy = self.busy();
        let mut revert = None;
        for (i, b) in self.backups.iter().enumerate() {
            card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tag_name(&b.tag)).strong().size(15.0));
                    chip(ui, &engine::elapsed_since(b.stamp), MUTED);
                    chip(ui, &plural(b.labels.len(), "cambio", "cambios"), ACCENT);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let can = !busy && (admin || !b.needs_admin);
                        let r = ui.add_enabled(can, egui::Button::new("Revertir"));
                        if r.clicked() {
                            revert = Some(i);
                        }
                        if !admin && b.needs_admin {
                            r.on_disabled_hover_text("Necesita permisos de administrador");
                        }
                        if ui.button("Mostrar archivo").clicked() {
                            let _ = std::process::Command::new("explorer")
                                .arg(format!("/select,{}", b.path.display()))
                                .spawn();
                        }
                    });
                });
                egui::CollapsingHeader::new("Ver cambios")
                    .id_salt(("bk", i))
                    .show(ui, |ui| {
                        for l in &b.labels {
                            ui.label(RichText::new(l).color(MUTED).size(12.0));
                        }
                    });
            });
        }
        if let Some(i) = revert {
            self.confirm = Some(Confirm::Revert(i));
        }
    }

    // ---------- Marco ----------

    fn header(&mut self, ui: &mut Ui) {
        Frame::new()
            .fill(PANEL)
            .inner_margin(Margin::symmetric(18, 10))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("winlite").size(20.0).strong().color(ACCENT));
                    ui.label(
                        RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                            .color(MUTED)
                            .size(12.0),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let busy = self.busy();
                        if ui
                            .add_enabled(!busy, egui::Button::new("Volver a revisar"))
                            .clicked()
                        {
                            self.start_scan();
                        }
                        if self.admin() {
                            chip(ui, "Administrador", OK);
                        } else {
                            chip(ui, "Sin administrador", WARN);
                        }
                    });
                });
            });
        if !self.admin() {
            Frame::new()
                .fill(WARN.gamma_multiply(0.14))
                .inner_margin(Margin::symmetric(18, 8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(
                                "Puedes revisar todo, pero para aplicar cambios necesitas permisos de administrador.",
                            )
                            .color(WARN),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.button("Reiniciar como administrador").clicked() {
                                match sys::relaunch_elevated(&[]) {
                                    Ok(_) => {
                                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close)
                                    }
                                    Err(e) => self.notice = Some(format!("No se pudo elevar: {e}")),
                                }
                            }
                        });
                    });
                });
        }
        if let Some(n) = self.notice.clone() {
            Frame::new()
                .fill(DANGER.gamma_multiply(0.16))
                .inner_margin(Margin::symmetric(18, 8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(n).color(DANGER));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.small_button("Cerrar").clicked() {
                                self.notice = None;
                            }
                        });
                    });
                });
        }
        if let Some(s) = &self.summary {
            let (color, text) = if s.failures == 0 {
                (
                    OK,
                    format!("{}. Reinicia el equipo para que todo surta efecto.", s.what),
                )
            } else {
                (
                    DANGER,
                    format!("{} con {} fallos. Revisa el registro.", s.what, s.failures),
                )
            };
            let mut close = false;
            Frame::new()
                .fill(color.gamma_multiply(0.14))
                .inner_margin(Margin::symmetric(18, 8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(text).color(color).strong());
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            close = ui.small_button("Cerrar").clicked();
                        });
                    });
                });
            if close {
                self.summary = None;
            }
        }
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        ui.add_space(10.0);
        for (tab, name) in TABS {
            let badge = self.tab_count(*tab);
            if nav_item(ui, name, self.tab == *tab, badge).clicked() {
                self.tab = *tab;
            }
        }
    }

    fn action_bar(&mut self, ui: &mut Ui) {
        let plan = self.build_plan();
        let admin = self.admin();
        Frame::new()
            .fill(PANEL)
            .inner_margin(Margin::symmetric(18, 10))
            .show(ui, |ui| {
                if matches!(self.job, Job::Running { .. }) {
                    let (d, t) = self.progress;
                    let frac = if t == 0 {
                        0.0
                    } else {
                        (d as f32 / t as f32).min(1.0)
                    };
                    ui.horizontal(|ui| {
                        ui.spinner();
                        let text = if t == 0 {
                            "Trabajando...".to_string()
                        } else {
                            format!("{d} de {t}")
                        };
                        ui.add(
                            egui::ProgressBar::new(frac)
                                .desired_width((ui.available_width() - 20.0).max(100.0))
                                .text(text),
                        );
                    });
                    return;
                }
                ui.horizontal(|ui| {
                    if self.scan.is_none() {
                        ui.label(RichText::new("Revisando el sistema...").color(MUTED));
                    } else if plan.is_empty() {
                        ui.label(RichText::new("No hay cambios marcados").color(MUTED));
                    } else {
                        ui.label(
                            RichText::new(format!(
                                "{} marcados",
                                plural(plan.steps(), "cambio", "cambios")
                            ))
                            .strong(),
                        );
                        if plan.irreversible() > 0 {
                            chip(
                                ui,
                                &format!("sin deshacer: {}", plan.irreversible()),
                                DANGER,
                            );
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let need = plan.needs_admin() && !admin;
                        let can = !plan.is_empty() && !self.busy() && !need;
                        let r = ui.add_enabled(can, accent_button("Aplicar cambios"));
                        if need {
                            r.on_disabled_hover_text("Necesita permisos de administrador");
                        } else if r.clicked() {
                            self.confirm = Some(Confirm::Apply(Box::new(plan.clone())));
                        }
                        let label = if self.show_log {
                            "Ocultar registro"
                        } else {
                            "Ver registro"
                        };
                        if ui.button(label).clicked() {
                            self.show_log = !self.show_log;
                        }
                    });
                });
            });
    }

    fn log_panel(&mut self, ui: &mut Ui) {
        Frame::new()
            .fill(Color32::from_rgb(10, 13, 18))
            .inner_margin(Margin::symmetric(18, 8))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Registro").strong());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button("Copiar").clicked() {
                            ui.ctx().copy_text(self.log.join("\n"));
                        }
                    });
                });
                egui::ScrollArea::vertical()
                    .stick_to_bottom(true)
                    .max_height(170.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        if self.log.is_empty() {
                            ui.label(
                                RichText::new("Aquí aparecerá lo que se vaya haciendo.")
                                    .color(MUTED),
                            );
                        }
                        for l in &self.log {
                            let color = if l.starts_with("FALLO") || l.starts_with("ERROR") {
                                DANGER
                            } else if l.starts_with("OK") {
                                OK
                            } else {
                                Color32::from_rgb(190, 198, 207)
                            };
                            ui.label(RichText::new(l).monospace().size(12.0).color(color));
                        }
                    });
            });
    }

    fn confirm_dialog(&mut self, ctx: &egui::Context) {
        let Some(c) = self.confirm.take() else { return };
        let mut keep = true;
        let mut run = false;
        let open_now: Vec<&str> = match &c {
            Confirm::Apply(plan) => plan
                .browsers
                .iter()
                .filter(|b| browser::is_running(&b.info.user_data))
                .map(|b| b.info.id)
                .collect(),
            Confirm::Revert(_) => vec![],
        };
        let mut close_now = self.sel.close_browsers;
        egui::Modal::new(egui::Id::unique("confirm")).show(ctx, |ui| {
            ui.set_width(430.0);
            match &c {
                Confirm::Apply(plan) => {
                    ui.label(
                        RichText::new("¿Aplicar los cambios marcados?")
                            .size(18.0)
                            .strong(),
                    );
                    ui.add_space(6.0);
                    let line = |ui: &mut Ui, n: usize, t: &str| {
                        if n > 0 {
                            ui.label(format!("•  {t}: {n}"));
                        }
                    };
                    line(
                        ui,
                        plan.rows2.len(),
                        "Ajustes de privacidad, servicios y tareas",
                    );
                    line(ui, plan.startup.len(), "Programas de inicio a desactivar");
                    line(ui, plan.rows4.len(), "Ajustes de interfaz y rendimiento");
                    line(ui, plan.defender.len(), "Exclusiones de Defender");
                    if let Some(g) = plan.wsl_gb {
                        ui.label(format!("•  Límite de WSL2: {g} GB"));
                    }
                    for b in &plan.browsers {
                        ui.label(format!(
                            "•  {}: {}",
                            b.info.name,
                            plural(b.steps(), "ajuste", "ajustes")
                        ));
                    }
                    if plan.power {
                        ui.label("•  Plan de energía «Máximo rendimiento»");
                    }
                    if plan.restore_point {
                        ui.label("•  Punto de restauración previo");
                    }
                    let open: Vec<&str> = plan
                        .browsers
                        .iter()
                        .filter(|b| !b.flags.is_empty() && open_now.contains(&b.info.id))
                        .map(|b| b.info.name)
                        .collect();
                    if !open.is_empty() {
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(format!(
                                "Para cambiar sus flags hay que cerrar: {}.",
                                open.join(", ")
                            ))
                            .color(WARN),
                        );
                        ui.checkbox(
                            &mut close_now,
                            "Cerrarlos ahora (las pestañas se recuperan con Ctrl+Mayús+T)",
                        );
                        if !close_now {
                            ui.label(
                                RichText::new(
                                    "Sin cerrarlos, los flags fallarán; lo demás se aplica.",
                                )
                                .color(MUTED)
                                .size(12.0),
                            );
                        }
                    }
                    if plan.irreversible() > 0 {
                        ui.add_space(6.0);
                        Frame::new()
                            .fill(DANGER.gamma_multiply(0.14))
                            .corner_radius(8)
                            .inner_margin(Margin::same(10))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new("Esto no se puede deshacer:")
                                        .color(DANGER)
                                        .strong(),
                                );
                                if !plan.appx.is_empty() {
                                    ui.label(format!(
                                        "•  Apps de Microsoft a quitar: {}",
                                        plan.appx.len()
                                    ));
                                }
                                if let Some(c) = plan.clean {
                                    ui.label(format!(
                                        "•  Limpieza de disco: {}",
                                        plural(c.count(), "acción", "acciones")
                                    ));
                                }
                            });
                    }
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("Lo demás se guarda en un respaldo para revertirlo.")
                            .color(MUTED),
                    );
                }
                Confirm::Revert(i) => {
                    ui.label(
                        RichText::new("¿Revertir este respaldo?")
                            .size(18.0)
                            .strong(),
                    );
                    if let Some(b) = self.backups.get(*i) {
                        ui.label(format!(
                            "{}: {} volverán a su valor anterior.",
                            tag_name(&b.tag),
                            plural(b.labels.len(), "cambio", "cambios")
                        ));
                    }
                }
            }
            ui.add_space(10.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let label = if matches!(c, Confirm::Apply(_)) {
                    "Aplicar"
                } else {
                    "Revertir"
                };
                if ui.add(accent_button(label)).clicked() {
                    run = true;
                    keep = false;
                }
                if ui.button("Cancelar").clicked() {
                    keep = false;
                }
            });
        });
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            keep = false;
        }
        self.sel.close_browsers = close_now;
        if run {
            match c {
                Confirm::Apply(mut plan) => {
                    plan.browsers.iter_mut().for_each(|b| b.close = close_now);
                    self.start_apply(*plan)
                }
                Confirm::Revert(i) => {
                    if let Some(b) = self.backups.get(i) {
                        let path = b.path.clone();
                        self.start_revert(path);
                    }
                }
            }
        } else if keep {
            self.confirm = Some(c);
        }
    }
}

fn tag_name(tag: &str) -> &'static str {
    match tag {
        "fase2" => "Privacidad y servicios",
        "fase3" => "Programas de inicio",
        "fase4" => "Interfaz y rendimiento",
        "fase6" => "Exclusiones de Defender",
        "fase7" => "Límite de WSL2",
        "fase8" => "Navegadores",
        "fase9" => "Plan de energía",
        _ => "Respaldo",
    }
}

fn row_ui(ui: &mut Ui, row: &Row, sel: &mut bool) {
    let enabled = row.st == St::Pending;
    ui.horizontal(|ui| {
        let mut v = if enabled { *sel } else { row.st == St::Applied };
        ui.add_enabled(enabled, egui::Checkbox::new(&mut v, row.desc.as_str()))
            .on_hover_text(row.detail());
        if enabled {
            *sel = v;
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| match row.st {
            St::Applied => chip(ui, "aplicado", OK),
            St::Pending => chip(
                ui,
                &format!("ahora {}, quedará {}", row.cur, row.target()),
                WARN,
            ),
            St::Missing => chip(ui, "no existe en este equipo", MUTED),
        });
    });
}

fn browser_ui(ui: &mut Ui, b: &BrowserState, sel: &mut BrowserSel) {
    let Some(kind) = browser::kind(b.info.id) else {
        return;
    };
    let pending = b.rows.iter().filter(|r| r.st == St::Pending).count()
        + b.flags.iter().filter(|a| !**a).count();
    card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(b.info.name).strong().size(15.0));
            if let Some(v) = &b.info.version {
                ui.label(RichText::new(v).color(MUTED).size(12.0));
            }
            chip(
                ui,
                &plural(pending, "pendiente", "pendientes"),
                if pending > 0 { WARN } else { OK },
            );
            if b.running {
                chip(ui, "abierto", ACCENT);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.small_button("Ninguno").clicked() {
                    sel.rows.iter_mut().for_each(|x| *x = false);
                    sel.flags.iter_mut().for_each(|x| *x = false);
                }
                if ui.small_button("Recomendado").clicked() {
                    *sel = BrowserSel::recommended(b);
                }
            });
        });
        if kind.policy_key.is_none() {
            ui.label(RichText::new("No admite directivas: solo flags.").color(MUTED));
        }
        for group in browser::Group::ALL {
            let idx: Vec<usize> = kind
                .tweaks()
                .enumerate()
                .filter(|(_, t)| t.group == group)
                .map(|(i, _)| i)
                .collect();
            if idx.is_empty() {
                continue;
            }
            let todo = idx.iter().filter(|i| b.rows[**i].st == St::Pending).count();
            let marked = idx.iter().filter(|i| sel.rows[**i]).count();
            let header = if todo == 0 {
                format!("{} (todo aplicado)", group.title())
            } else {
                format!("{} ({marked} de {todo} marcados)", group.title())
            };
            egui::CollapsingHeader::new(header)
                .id_salt((b.info.id, group.title()))
                .show(ui, |ui| {
                    for i in &idx {
                        row_ui(ui, &b.rows[*i], &mut sel.rows[*i]);
                    }
                });
        }
        let marked = sel.flags.iter().filter(|x| **x).count();
        egui::CollapsingHeader::new(format!("Flags ({})", plural(marked, "marcado", "marcados")))
            .id_salt((b.info.id, "flags"))
            .show(ui, |ui| {
                for (i, f) in browser::FLAGS.iter().enumerate() {
                    ui.horizontal(|ui| {
                        let active = b.flags[i];
                        let mut v = active || sel.flags[i];
                        ui.add_enabled(!active, egui::Checkbox::new(&mut v, f.desc))
                            .on_hover_text(f.id);
                        if !active {
                            sel.flags[i] = v;
                        }
                        if active {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                chip(ui, "activado", OK)
                            });
                        }
                    });
                }
            });
    });
}

fn startup_ui(ui: &mut Ui, e: &StartupEntry, on: &mut bool) {
    ui.horizontal(|ui| {
        let mut v = if e.off { true } else { *on };
        ui.add_enabled(!e.off, egui::Checkbox::new(&mut v, e.name.as_str()))
            .on_hover_text(format!("{}\\{}", e.hive, e.approved));
        if !e.off {
            *on = v;
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if e.off {
                chip(ui, "ya desactivado", OK);
            } else {
                chip(ui, "se inicia con Windows", WARN);
            }
        });
    });
}

impl eframe::App for App {
    fn logic(&mut self, _ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll();
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        egui::Panel::top("header")
            .frame(Frame::new())
            .show(ui, |ui| self.header(ui));
        egui::Panel::bottom("accion")
            .frame(Frame::new())
            .show(ui, |ui| {
                if self.show_log {
                    self.log_panel(ui);
                }
                self.action_bar(ui);
            });
        egui::Panel::left("menu")
            .exact_size(220.0)
            .resizable(false)
            .frame(
                Frame::new()
                    .fill(PANEL)
                    .inner_margin(Margin::symmetric(10, 0)),
            )
            .show(ui, |ui| self.sidebar(ui));
        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(BG)
                    .inner_margin(Margin::symmetric(22, 14)),
            )
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let running = matches!(self.job, Job::Running { .. });
                        ui.add_enabled_ui(!running, |ui| match self.tab {
                            Tab::Resumen => self.page_resumen(ui),
                            Tab::Privacidad => {
                                page_title(
                                    ui,
                                    "Privacidad y servicios",
                                    "Telemetría, historial de actividad, servicios y tareas de recopilación.",
                                );
                                self.rows_section(ui, "Directivas de privacidad", 2, |i| {
                                    matches!(i, Item::Reg(..))
                                });
                                self.rows_section(ui, "Servicios", 2, |i| {
                                    matches!(i, Item::Svc(..))
                                });
                                self.rows_section(ui, "Tareas programadas", 2, |i| {
                                    matches!(i, Item::Task(_))
                                });
                            }
                            Tab::Inicio => self.page_inicio(ui),
                            Tab::Interfaz => {
                                page_title(
                                    ui,
                                    "Interfaz y rendimiento",
                                    "Animaciones, sugerencias, Xbox Game Bar, Modo Juego e Inicio rápido.",
                                );
                                self.power_card(ui);
                                self.rows_section(ui, "Ajustes", 4, |_| true);
                            }
                            Tab::Navegadores => self.page_navegadores(ui),
                            Tab::Limpieza => self.page_limpieza(ui),
                            Tab::Defender => self.page_defender(ui),
                            Tab::Wsl => self.page_wsl(ui),
                            Tab::Respaldos => self.page_respaldos(ui),
                        });
                    });
            });
        self.confirm_dialog(&ctx);
    }
}

pub fn run() {
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("winlite")
            .with_icon(app_icon())
            .with_inner_size([1060.0, 720.0])
            .with_min_inner_size([880.0, 560.0]),
        ..Default::default()
    };
    let res = eframe::run_native(
        "winlite",
        opts,
        Box::new(|cc| {
            apply_theme(&cc.egui_ctx);
            Ok(Box::new(App::new(cc.egui_ctx.clone())))
        }),
    );
    if let Err(e) = res {
        // En pruebas automaticas no se abre un dialogo que bloquearia el proceso.
        if std::env::var_os("WINLITE_SHOT").is_some() {
            std::process::exit(4);
        }
        rfd::MessageDialog::new()
            .set_title("winlite")
            .set_level(rfd::MessageLevel::Error)
            .set_description(format!(
                "No se pudo abrir la ventana: {e}\n\nPuedes usar winlite-cli.exe, la versión de consola."
            ))
            .show();
    }
}

// ---------- Utilidad de desarrollo: captura de pantalla desde la GPU ----------

/// PNG RGBA sin compresion (bloques "stored"): suficiente para inspeccionar la interfaz.
fn encode_png(w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
    fn crc(data: &[u8]) -> u32 {
        let mut c = 0xFFFF_FFFFu32;
        for b in data {
            c ^= *b as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 {
                    0xEDB8_8320 ^ (c >> 1)
                } else {
                    c >> 1
                };
            }
        }
        !c
    }
    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend((data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend(data);
        out.extend(&body);
        out.extend(crc(&body).to_be_bytes());
    }
    let mut raw = Vec::with_capacity((w as usize * 4 + 1) * h as usize);
    for row in rgba.chunks(w as usize * 4) {
        raw.push(0);
        raw.extend(row);
    }
    let mut z = vec![0x78, 0x01];
    let mut chunks = raw.chunks(65535).peekable();
    while let Some(c) = chunks.next() {
        z.push(chunks.peek().is_none() as u8);
        z.extend((c.len() as u16).to_le_bytes());
        z.extend((!(c.len() as u16)).to_le_bytes());
        z.extend(c);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for x in &raw {
        a = (a + *x as u32) % 65521;
        b = (b + a) % 65521;
    }
    z.extend(((b << 16) | a).to_be_bytes());
    let mut ihdr = Vec::new();
    ihdr.extend(w.to_be_bytes());
    ihdr.extend(h.to_be_bytes());
    ihdr.extend([8, 6, 0, 0, 0]);
    let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    chunk(&mut png, b"IHDR", &ihdr);
    chunk(&mut png, b"IDAT", &z);
    chunk(&mut png, b"IEND", &[]);
    png
}

/// Con `WINLITE_SHOT=ruta.png` guarda lo que dibuja la GPU a los pocos segundos y cierra.
fn schedule_screenshot(ctx: &egui::Context) {
    let Ok(path) = std::env::var("WINLITE_SHOT") else {
        return;
    };
    let ctx = ctx.clone();
    thread::spawn(move || {
        // Espera a que termine el escaneo (maximo 90 s) y un instante para que se dibuje.
        for _ in 0..900 {
            if SCAN_READY.load(std::sync::atomic::Ordering::Relaxed) {
                break;
            }
            thread::sleep(std::time::Duration::from_millis(100));
        }
        thread::sleep(std::time::Duration::from_millis(1500));
        ctx.request_screenshot(move |img| {
            let [w, h] = img.resolution();
            let _ = std::fs::write(&path, encode_png(w as u32, h as u32, img.as_raw()));
            // Codigo 3 si la imagen es de un solo color (la interfaz no se dibujo).
            let raw = img.as_raw();
            let varied = raw.chunks(4).any(|p| p != &raw[..4]);
            std::process::exit(if varied { 0 } else { 3 });
        });
        // La captura se entrega en un fotograma posterior: hay que seguir repintando.
        for _ in 0..300 {
            ctx.request_repaint();
            thread::sleep(std::time::Duration::from_millis(100));
        }
        std::process::exit(5);
    });
}

/// Icono de la ventana (el mismo que `build.rs` incrusta en el .exe).
fn app_icon() -> egui::IconData {
    const N: usize = 64;
    egui::IconData {
        rgba: crate::icon::rgba(N),
        width: N as u32,
        height: N as u32,
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn reg_row(st: St) -> Row {
        let item = crate::profile::RegItem {
            phase: 4,
            desc: "x".into(),
            hive: "HKCU".into(),
            path: r"Software\winlite-test".into(),
            name: "A".into(),
            value: crate::profile::RegValue::Dword(1),
        };
        Row {
            st,
            cur: "0".into(),
            desc: "x".into(),
            item: Item::Reg(item, None),
        }
    }

    fn scan() -> Scan {
        Scan {
            admin: true,
            p2: vec![
                reg_row(St::Pending),
                reg_row(St::Applied),
                reg_row(St::Missing),
            ],
            p4: vec![reg_row(St::Pending)],
            startup: vec![],
            appx: vec![("MSTeams".into(), "MSTeams_1".into())],
            appx_error: None,
            defender: vec![
                ("C:\\a".into(), DefState::Pending),
                ("C:\\b".into(), DefState::Done),
            ],
            wsl_memory: None,
            browsers: vec![],
            power: None,
        }
    }

    fn with_browser() -> Scan {
        let row = |st| reg_row(st);
        let kind = browser::kind("chrome").unwrap();
        let mut rows: Vec<Row> = kind.tweaks().map(|_| row(St::Pending)).collect();
        rows[0] = row(St::Applied);
        let mut s = scan();
        s.browsers = vec![BrowserState {
            info: browser::Installed {
                id: "chrome",
                name: "Google Chrome",
                exe: "chrome.exe".into(),
                user_data: "no-existe".into(),
                version: None,
            },
            rows,
            flags: vec![false; browser::FLAGS.len()],
            running: false,
        }];
        s.power = Some(crate::power::State {
            active: crate::power::Plan {
                guid: "381b4222-f694-41f0-9685-ff5bb260df2e".into(),
                name: "Equilibrado".into(),
                active: true,
            },
            plans: vec![],
            battery: false,
        });
        s
    }

    #[test]
    fn recommended_covers_browsers_but_not_tradeoffs_or_power() {
        let sc = with_browser();
        let kind = browser::kind("chrome").unwrap();
        let p = plan_from(&sc, &Sel::recommended(&sc, 16));
        let recommended = kind.tweaks().filter(|t| t.recommended).count();
        // El primero ya estaba aplicado y es recomendado.
        assert_eq!(p.browsers[0].rows.len(), recommended - 1);
        assert_eq!(p.browsers[0].flags.len(), 1);
        assert!(!p.power && p.needs_admin());

        let all = plan_from(&sc, &Sel::all_pending(&sc, 16));
        assert_eq!(all.browsers[0].rows.len(), kind.tweaks().count() - 1);
        assert!(all.power);
        let none = plan_from(&sc, &Sel::recommended(&sc, 16).none());
        assert!(none.browsers.is_empty() && !none.power);
    }

    #[test]
    fn recommended_selects_only_reversible_pending() {
        let (sc, s) = (scan(), Sel::recommended(&scan(), 16));
        assert_eq!(s.p2, vec![true, false, false]);
        assert_eq!(s.appx, vec![false]);
        assert_eq!(s.defender, vec![true, false]);
        assert_eq!(s.clean, [false; 3]);
        assert_eq!(s.wsl_gb, 8);
        let p = plan_from(&sc, &s);
        assert_eq!((p.rows2.len(), p.rows4.len(), p.defender.len()), (1, 1, 1));
        assert!(p.restore_point && p.appx.is_empty() && p.clean.is_none());
        assert_eq!(p.irreversible(), 0);
        assert_eq!(p.steps(), 1 + 1 + 1 + 1);
    }

    #[test]
    fn marking_everything_flags_irreversible_changes() {
        let p = plan_from(&scan(), &Sel::all_pending(&scan(), 16));
        assert_eq!(p.appx.len(), 1);
        assert_eq!(p.clean.map(|c| c.count()), Some(3));
        assert_eq!(p.irreversible(), 4);
        assert!(p.needs_admin());
    }

    #[test]
    fn nothing_marked_means_empty_plan_and_no_restore_point() {
        let sc = scan();
        let p = plan_from(&sc, &Sel::recommended(&sc, 16).none());
        assert!(p.is_empty() && !p.restore_point && !p.needs_admin());
    }

    #[test]
    fn applied_or_missing_rows_are_never_planned() {
        let sc = scan();
        let mut s = Sel::recommended(&sc, 16);
        s.p2 = vec![true, true, true];
        assert_eq!(plan_from(&sc, &s).rows2.len(), 1);
    }

    #[test]
    fn user_only_changes_do_not_need_admin() {
        let mut sc = scan();
        sc.admin = false;
        let mut s = Sel::recommended(&sc, 16).none();
        s.restore = true;
        s.p4 = vec![true];
        s.wsl = true;
        assert!(!plan_from(&sc, &s).needs_admin());
    }

    #[test]
    fn png_encoder_produces_valid_header_and_size() {
        let png = encode_png(2, 2, &[255; 16]);
        assert_eq!(&png[..8], &[0x89, b'P', b'N', b'G', 13, 10, 26, 10]);
        assert_eq!(&png[png.len() - 8..png.len() - 4], b"IEND");
    }

    #[test]
    fn icon_has_expected_size() {
        let i = app_icon();
        assert_eq!(i.rgba.len(), (i.width * i.height * 4) as usize);
        assert!(i.rgba.chunks(4).any(|p| p[3] == 0) && i.rgba.chunks(4).any(|p| p[3] == 255));
    }
}
