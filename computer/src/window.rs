//! The window: how Orbot is doing, the Playdate's code, the folder and the permissions.

use std::{
    sync::{Arc, Mutex, atomic::Ordering::SeqCst},
    time::Duration,
};

use anyhow::{Result, anyhow};
use eframe::egui::{
    self, Align, Button, Color32, FontId, Frame, Layout, Margin, RichText, Sense, Stroke, TextEdit, TextStyle, Ui, vec2,
};
use tokio::runtime::Handle;

use crate::{
    ai::Engine,
    language::ui_text,
    service::{Settings, Stage, Service},
};

const GRAY: Color32 = Color32::from_gray(95);
const RED: Color32 = Color32::from_rgb(180, 30, 30);
const CLAUDE: &str = "https://code.claude.com/docs/en/quickstart";
const CODEX: &str = "https://developers.openai.com/codex/cli";

pub fn open(service: Arc<Service>, rt: Handle, repeated: bool) -> Result<()> {
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../../packaging/orbot.png"))?;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([440.0, 535.0])
            .with_min_inner_size([400.0, 320.0])
            .with_app_id("orbot")
            .with_icon(icon),
        ..Default::default()
    };
    eframe::run_native(
        "Orbot",
        options,
        Box::new(move |cc| {
            apply_style(&cc.egui_ctx);
            Ok(Box::new(Window { service, rt, repeated, code: String::new(), pairing: Arc::default() }))
        }),
    )
    .map_err(|e| anyhow!("{e}"))
}

/// Black and white, like the console.
fn apply_style(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Light);
    ctx.all_styles_mut(|s| {
        s.text_styles = [
            (TextStyle::Heading, FontId::proportional(26.0)),
            (TextStyle::Body, FontId::proportional(15.0)),
            (TextStyle::Button, FontId::proportional(15.0)),
            (TextStyle::Small, FontId::proportional(13.0)),
            (TextStyle::Monospace, FontId::monospace(24.0)),
        ]
        .into();
        s.spacing.item_spacing = vec2(10.0, 8.0);
        s.spacing.button_padding = vec2(14.0, 8.0);
        let v = &mut s.visuals;
        v.panel_fill = Color32::WHITE;
        v.override_text_color = None;
        v.hyperlink_color = Color32::BLACK;
        v.selection.bg_fill = Color32::from_gray(205);
        v.selection.stroke = Stroke::new(1.5, Color32::BLACK);
        for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active] {
            w.fg_stroke = Stroke::new(1.5, Color32::BLACK);
            w.corner_radius = 8.into();
        }
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, Color32::from_gray(215));
        v.widgets.inactive.bg_stroke = Stroke::new(1.0, Color32::from_gray(120));
    });
}

#[derive(Default)]
enum Pairing {
    #[default]
    No,
    Trying,
    Done(Result<String, String>),
}

struct Window {
    service: Arc<Service>,
    rt: Handle,
    repeated: bool,
    code: String,
    pairing: Arc<Mutex<Pairing>>,
}

impl eframe::App for Window {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        ui.ctx().request_repaint_after(Duration::from_millis(300));
        Frame::new().fill(Color32::WHITE).inner_margin(Margin::same(28)).show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            egui::ScrollArea::vertical().show(ui, |ui| self.contents(ui));
        });
    }
}

impl Window {
    fn contents(&mut self, ui: &mut Ui) {
        let stage = if self.repeated {
            Stage::Failed(ui_text("Orbot ya está abierto en otra ventana.", "Orbot is already open in another window.").into())
        } else {
            self.service.panel.stage.lock().unwrap().clone()
        };
        self.header(ui, &stage);
        if self.repeated {
            return;
        }
        match &stage {
            Stage::Downloading(done, total) => {
                ui.add(egui::ProgressBar::new(*done as f32 / (*total).max(1) as f32).fill(Color32::BLACK).desired_height(10.0));
                small(ui, ui_text("Solo la primera vez. Se quedan en tu ordenador.", "Only the first time. They stay on your computer."));
            }
            Stage::NeedsAi => {
                ui.label(ui_text(
                    "Orbot usa la IA que ya tengas en este ordenador. Instala una, inicia sesión y Orbot seguirá solo.",
                    "Orbot uses the AI already on this computer. Install one, sign in, and Orbot will carry on by itself.",
                ));
                ui.horizontal(|ui| {
                    ui.hyperlink_to("Claude Code", CLAUDE);
                    ui.hyperlink_to("Codex", CODEX);
                });
            }
            Stage::Failed(_) => {
                if ui.button(ui_text("Reintentar", "Try again")).clicked() {
                    self.service.retry();
                }
            }
            Stage::Ready => self.code(ui),
            _ => {}
        }
        divider(ui);
        self.folder(ui);
        divider(ui);
        small(ui, ui_text(
            "Deja Orbot abierto mientras uses la Playdate. Puedes minimizarlo.",
            "Keep Orbot open while you use your Playdate. You can minimise it.",
        ));
    }

    fn header(&self, ui: &mut Ui, stage: &Stage) {
        let panel = &self.service.panel;
        let connected = panel.console.load(SeqCst);
        let (text, color) = match stage {
            Stage::Ready if connected => (ui_text("Playdate conectada", "Playdate connected").to_owned(), GRAY),
            Stage::Ready if !panel.bridge.load(SeqCst) => (ui_text("Conectando a internet…", "Connecting to the internet…").into(), GRAY),
            Stage::Ready => (ui_text("Listo. Abre Orbot en la Playdate.", "Ready. Open Orbot on your Playdate.").into(), GRAY),
            Stage::Failed(e) => (e.clone(), RED),
            p => (p.text(), GRAY),
        };
        ui.horizontal(|ui| {
            let (area, _) = ui.allocate_exact_size(vec2(56.0, 56.0), Sense::hover());
            let (center, painter) = (area.center(), ui.painter());
            match stage {
                Stage::Ready => {
                    painter.circle_filled(center, if connected { 26.0 } else { 18.0 }, Color32::BLACK);
                }
                Stage::Failed(_) | Stage::NeedsFolder | Stage::NeedsAi => {
                    painter.circle_stroke(center, 18.0, Stroke::new(3.0, Color32::BLACK));
                }
                _ => {
                    for side in [-1.0, 1.0] {
                        painter.circle_filled(center + vec2(side * 13.0, 0.0), 9.0, Color32::BLACK);
                    }
                }
            }
            ui.vertical(|ui| {
                ui.heading(RichText::new("Orbot").strong());
                ui.label(RichText::new(text).color(color));
            });
        });
        ui.add_space(8.0);
    }

    fn code(&mut self, ui: &mut Ui) {
        let first = self.service.app().is_some_and(|a| a.consoles.none());
        divider(ui);
        let title = ui.label(RichText::new(if first { ui_text("Conecta tu Playdate", "Pair your Playdate") } else { ui_text("Añadir otra Playdate", "Pair another Playdate") }).strong());
        ui.label(ui_text("Escribe el código que muestra en pantalla.", "Type the code shown on its screen."));
        let trying = matches!(*self.pairing.lock().unwrap(), Pairing::Trying);
        ui.horizontal(|ui| {
            let area = TextEdit::singleline(&mut self.code).font(TextStyle::Monospace).hint_text("000 000 000").desired_width(190.0).align(egui::Align2::LEFT_CENTER);
            let area = ui.add_enabled(!trying, area).labelled_by(title.id);
            self.code.retain(|c| c.is_ascii_digit() || c == ' ');
            let complete = self.code.chars().filter(|c| *c != ' ').count() == 9;
            let enter = area.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let button = Button::new(RichText::new(ui_text("Conectar", "Pair")).color(Color32::WHITE)).fill(Color32::BLACK);
            if (ui.add_enabled(complete && !trying, button).clicked() || enter && complete) && !trying {
                *self.pairing.lock().unwrap() = Pairing::Trying;
                let (service, state, code) = (self.service.clone(), self.pairing.clone(), std::mem::take(&mut self.code));
                self.rt.spawn(async move {
                    let r = service.pair(&code).await;
                    *state.lock().unwrap() = Pairing::Done(r);
                });
            }
        });
        match &*self.pairing.lock().unwrap() {
            Pairing::No => {}
            Pairing::Trying => small(ui, ui_text("Conectando…", "Pairing…")),
            Pairing::Done(Ok(t)) => small(ui, t),
            Pairing::Done(Err(t)) => drop(ui.label(RichText::new(t).color(RED))),
        }
    }

    fn folder(&mut self, ui: &mut Ui) {
        let mut a = self.service.settings();
        let before = (a.changes, a.use_claude, a.use_codex);
        ui.label(RichText::new(ui_text("Carpeta que puede ver la IA", "Folder the AI can see")).strong());
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let choose = ui.button(ui_text("Elegir…", "Choose…")).clicked();
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let path = a.folder.as_ref().map(|c| c.display().to_string());
                    ui.add(egui::Label::new(path.unwrap_or_else(|| ui_text("Ninguna todavía", "None yet").into())).truncate());
                });
                if choose && let Some(c) = rfd::FileDialog::new().pick_folder() {
                    a.folder = Some(c);
                    self.save(a.clone());
                }
            });
        });
        ui.checkbox(&mut a.changes, ui_text("Dejar que modifique archivos de esa carpeta", "Let it change files in that folder"));
        small(ui, if a.changes {
            ui_text("Puede cambiar o borrar archivos. Ten copia o usa git.", "It can change or delete files. Keep a backup or use git.")
        } else {
            ui_text("Ahora solo puede leerla y buscar en internet.", "Right now it can only read it and search the web.")
        });
        let installed = self.service.panel.installed.lock().unwrap().clone();
        if !installed.is_empty() {
            ui.add_space(6.0);
            ui.label(RichText::new(ui_text("IA que puede usar la Playdate", "AI the Playdate can use")).strong());
            ui.horizontal_wrapped(|ui| {
                for (engine, used) in [(Engine::Claude, &mut a.use_claude), (Engine::Codex, &mut a.use_codex)] {
                    if installed.contains(&engine) {
                        ui.checkbox(used, engine.name());
                    } else {
                        let missing = ui_text("no instalado o sin sesión iniciada", "not installed or not signed in");
                        ui.add_enabled(false, egui::Checkbox::new(&mut false, format!("{}: {missing}", engine.name())));
                    }
                }
            });
        }
        if before != (a.changes, a.use_claude, a.use_codex) {
            self.save(a);
        }
    }

    fn save(&self, a: Settings) {
        if let Err(e) = self.service.apply(a) {
            eprintln!("Settings: {e:#}");
        }
    }
}

fn small(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).small().color(GRAY));
}

fn divider(ui: &mut Ui) {
    ui.add_space(6.0);
    ui.separator();
    ui.add_space(6.0);
}
