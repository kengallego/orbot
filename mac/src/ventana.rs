//! La ventana: cómo va Orbot, el código de la Playdate, la carpeta y los permisos.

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
    ia::Motor,
    idioma::aqui,
    servicio::{Ajustes, Paso, Servicio},
};

const GRIS: Color32 = Color32::from_gray(95);
const ROJO: Color32 = Color32::from_rgb(180, 30, 30);
const CLAUDE: &str = "https://code.claude.com/docs/en/quickstart";
const CODEX: &str = "https://developers.openai.com/codex/cli";

pub fn abrir(servicio: Arc<Servicio>, rt: Handle, repetido: bool) -> Result<()> {
    let icono = eframe::icon_data::from_png_bytes(include_bytes!("../../paquetes/orbot.png"))?;
    let opciones = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([440.0, 490.0])
            .with_min_inner_size([400.0, 320.0])
            .with_app_id("orbot")
            .with_icon(icono),
        ..Default::default()
    };
    eframe::run_native(
        "Orbot",
        opciones,
        Box::new(move |cc| {
            vestir(&cc.egui_ctx);
            Ok(Box::new(Ventana { servicio, rt, repetido, codigo: String::new(), emparejando: Arc::default() }))
        }),
    )
    .map_err(|e| anyhow!("{e}"))
}

/// Blanco y negro, como la consola.
fn vestir(ctx: &egui::Context) {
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
enum Emparejando {
    #[default]
    No,
    Probando,
    Hecho(Result<String, String>),
}

struct Ventana {
    servicio: Arc<Servicio>,
    rt: Handle,
    repetido: bool,
    codigo: String,
    emparejando: Arc<Mutex<Emparejando>>,
}

impl eframe::App for Ventana {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        ui.ctx().request_repaint_after(Duration::from_millis(300));
        Frame::new().fill(Color32::WHITE).inner_margin(Margin::same(28)).show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            egui::ScrollArea::vertical().show(ui, |ui| self.contenido(ui));
        });
    }
}

impl Ventana {
    fn contenido(&mut self, ui: &mut Ui) {
        let paso = if self.repetido {
            Paso::Fallo(aqui("Orbot ya está abierto en otra ventana.", "Orbot is already open in another window.").into())
        } else {
            self.servicio.panel.paso.lock().unwrap().clone()
        };
        self.cabecera(ui, &paso);
        if self.repetido {
            return;
        }
        match &paso {
            Paso::Descargando(van, total) => {
                ui.add(egui::ProgressBar::new(*van as f32 / (*total).max(1) as f32).fill(Color32::BLACK).desired_height(10.0));
                pequeno(ui, aqui("Solo la primera vez. Se quedan en tu ordenador.", "Only the first time. They stay on your computer."));
            }
            Paso::FaltaIa => {
                ui.label(aqui(
                    "Orbot usa la IA que ya tengas en este ordenador. Instala una, inicia sesión y Orbot seguirá solo.",
                    "Orbot uses the AI already on this computer. Install one, sign in, and Orbot will carry on by itself.",
                ));
                ui.horizontal(|ui| {
                    ui.hyperlink_to("Claude Code", CLAUDE);
                    ui.hyperlink_to("Codex", CODEX);
                });
            }
            Paso::Fallo(_) => {
                if ui.button(aqui("Reintentar", "Try again")).clicked() {
                    self.servicio.reintentar();
                }
            }
            Paso::Listo => self.codigo(ui),
            _ => {}
        }
        separar(ui);
        self.carpeta(ui, &paso);
        separar(ui);
        pequeno(ui, aqui(
            "Deja Orbot abierto mientras uses la Playdate. Puedes minimizarlo.",
            "Keep Orbot open while you use your Playdate. You can minimise it.",
        ));
    }

    fn cabecera(&self, ui: &mut Ui, paso: &Paso) {
        let panel = &self.servicio.panel;
        let conectada = panel.consola.load(SeqCst);
        let (texto, color) = match paso {
            Paso::Listo if conectada => (aqui("Playdate conectada", "Playdate connected").to_owned(), GRIS),
            Paso::Listo if !panel.puente.load(SeqCst) => (aqui("Conectando a internet…", "Connecting to the internet…").into(), GRIS),
            Paso::Listo => (aqui("Listo. Abre Orbot en la Playdate.", "Ready. Open Orbot on your Playdate.").into(), GRIS),
            Paso::Fallo(e) => (e.clone(), ROJO),
            p => (p.texto(), GRIS),
        };
        ui.horizontal(|ui| {
            let (caja, _) = ui.allocate_exact_size(vec2(56.0, 56.0), Sense::hover());
            let (centro, pincel) = (caja.center(), ui.painter());
            match paso {
                Paso::Listo => {
                    pincel.circle_filled(centro, if conectada { 26.0 } else { 18.0 }, Color32::BLACK);
                }
                Paso::Fallo(_) | Paso::FaltaCarpeta | Paso::FaltaIa => {
                    pincel.circle_stroke(centro, 18.0, Stroke::new(3.0, Color32::BLACK));
                }
                _ => {
                    for lado in [-1.0, 1.0] {
                        pincel.circle_filled(centro + vec2(lado * 13.0, 0.0), 9.0, Color32::BLACK);
                    }
                }
            }
            ui.vertical(|ui| {
                ui.heading(RichText::new("Orbot").strong());
                ui.label(RichText::new(texto).color(color));
            });
        });
        ui.add_space(8.0);
    }

    fn codigo(&mut self, ui: &mut Ui) {
        let primera = self.servicio.app().is_some_and(|a| a.consolas.ninguna());
        separar(ui);
        let titulo = ui.label(RichText::new(if primera { aqui("Conecta tu Playdate", "Pair your Playdate") } else { aqui("Añadir otra Playdate", "Pair another Playdate") }).strong());
        ui.label(aqui("Escribe el código que muestra en pantalla.", "Type the code shown on its screen."));
        let probando = matches!(*self.emparejando.lock().unwrap(), Emparejando::Probando);
        ui.horizontal(|ui| {
            let caja = TextEdit::singleline(&mut self.codigo).font(TextStyle::Monospace).hint_text("000 000 000").desired_width(190.0).align(egui::Align2::LEFT_CENTER);
            let caja = ui.add_enabled(!probando, caja).labelled_by(titulo.id);
            self.codigo.retain(|c| c.is_ascii_digit() || c == ' ');
            let completo = self.codigo.chars().filter(|c| *c != ' ').count() == 9;
            let intro = caja.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let boton = Button::new(RichText::new(aqui("Conectar", "Pair")).color(Color32::WHITE)).fill(Color32::BLACK);
            if (ui.add_enabled(completo && !probando, boton).clicked() || intro && completo) && !probando {
                *self.emparejando.lock().unwrap() = Emparejando::Probando;
                let (servicio, estado, codigo) = (self.servicio.clone(), self.emparejando.clone(), std::mem::take(&mut self.codigo));
                self.rt.spawn(async move {
                    let r = servicio.emparejar(&codigo).await;
                    *estado.lock().unwrap() = Emparejando::Hecho(r);
                });
            }
        });
        match &*self.emparejando.lock().unwrap() {
            Emparejando::No => {}
            Emparejando::Probando => pequeno(ui, aqui("Conectando…", "Pairing…")),
            Emparejando::Hecho(Ok(t)) => pequeno(ui, t),
            Emparejando::Hecho(Err(t)) => drop(ui.label(RichText::new(t).color(ROJO))),
        }
    }

    fn carpeta(&mut self, ui: &mut Ui, paso: &Paso) {
        let mut a = self.servicio.ajustes();
        let antes = (a.cambios, a.codex);
        ui.label(RichText::new(aqui("Carpeta que puede ver la IA", "Folder the AI can see")).strong());
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let elegir = ui.button(aqui("Elegir…", "Choose…")).clicked();
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let ruta = a.carpeta.as_ref().map(|c| c.display().to_string());
                    ui.add(egui::Label::new(ruta.unwrap_or_else(|| aqui("Ninguna todavía", "None yet").into())).truncate());
                });
                if elegir && let Some(c) = rfd::FileDialog::new().pick_folder() {
                    a.carpeta = Some(c);
                    self.guardar(a.clone());
                }
            });
        });
        ui.checkbox(&mut a.cambios, aqui("Dejar que modifique archivos de esa carpeta", "Let it change files in that folder"));
        pequeno(ui, if a.cambios {
            aqui("Puede cambiar o borrar archivos. Ten copia o usa git.", "It can change or delete files. Keep a backup or use git.")
        } else {
            aqui("Ahora solo puede leerla y buscar en internet.", "Right now it can only read it and search the web.")
        });
        if *paso == Paso::Listo && self.servicio.app().is_some_and(|app| app.motores.len() > 1) {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(aqui("Charlas nuevas con", "New chats with")).strong());
                ui.radio_value(&mut a.codex, false, Motor::Claude.nombre());
                ui.radio_value(&mut a.codex, true, Motor::Codex.nombre());
            });
        }
        if antes != (a.cambios, a.codex) {
            self.guardar(a);
        }
    }

    fn guardar(&self, a: Ajustes) {
        if let Err(e) = self.servicio.ajustar(a) {
            eprintln!("Ajustes: {e:#}");
        }
    }
}

fn pequeno(ui: &mut Ui, texto: &str) {
    ui.label(RichText::new(texto).small().color(GRIS));
}

fn separar(ui: &mut Ui) {
    ui.add_space(6.0);
    ui.separator();
    ui.add_space(6.0);
}
