//! Las charlas que ya guardan Claude Code y Codex en este ordenador. Solo se leen, y solo las de la carpeta permitida.

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    fs::{self, File},
    io::{BufRead, BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex},
    time::SystemTime,
};

use anyhow::Result;
use serde_json::Value;

use crate::{
    ia::{Motor, NOTA},
    idioma::Idioma,
};

const CUANTAS: usize = 30;
const REVISADAS: usize = 600;
const CABECERA: u64 = 1 << 20;
const COLA: u64 = 4 << 20;
const MAX_MENSAJE: usize = 2000;
const MAX_CHARLA: usize = 12_000;

#[derive(Clone, Debug)]
pub struct Entrada {
    pub motor: Motor,
    pub id: String,
    pub carpeta: PathBuf,
    pub titulo: String,
    archivo: PathBuf,
    cuando: SystemTime,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Voz {
    Persona,
    Ia,
}

/// Las más recientes primero.
pub fn listar(casa: &Path, carpeta: &Path) -> Vec<Entrada> {
    let mut archivos = Vec::new();
    for proyecto in hijos(&casa.join(".claude/projects")) {
        archivos.extend(hijos(&proyecto).into_iter().map(|a| (Motor::Claude, a))); // los subagentes van más adentro
    }
    archivos.extend(archivos_codex(casa).into_iter().map(|a| (Motor::Codex, a)));
    let mut archivos: Vec<_> = archivos
        .into_iter()
        .filter(|(_, a)| a.extension().is_some_and(|e| e == "jsonl"))
        .filter_map(|(m, a)| Some((fs::metadata(&a).ok()?.modified().ok()?, m, a)))
        .collect();
    archivos.sort_by_key(|(t, ..)| std::cmp::Reverse(*t));
    let nombres = nombres_codex(casa);
    archivos
        .into_iter()
        .take(REVISADAS)
        .filter_map(|(cuando, motor, archivo)| entrada(motor, archivo, cuando, carpeta, &nombres))
        .take(CUANTAS)
        .collect()
}

fn hijos(d: &Path) -> Vec<PathBuf> {
    fs::read_dir(d).map(|r| r.flatten().map(|e| e.path()).collect()).unwrap_or_default()
}

fn archivos_codex(casa: &Path) -> Vec<PathBuf> {
    let (mut pendientes, mut archivos) = (vec![casa.join(".codex/sessions")], Vec::new()); // año/mes/día
    while let Some(d) = pendientes.pop() {
        for h in hijos(&d) {
            if h.is_dir() { pendientes.push(h) } else { archivos.push(h) }
        }
    }
    archivos
}

fn nombres_codex(casa: &Path) -> HashMap<String, String> {
    let Ok(f) = File::open(casa.join(".codex/session_index.jsonl")) else { return HashMap::new() };
    lineas(f)
        .filter_map(|e| Some((e["id"].as_str()?.to_owned(), e["thread_name"].as_str()?.to_owned())))
        .collect()
}

fn lineas(f: impl Read) -> impl Iterator<Item = Value> {
    BufReader::new(f).split(b'\n').map_while(Result::ok).filter_map(|l| serde_json::from_slice(&l).ok())
}

fn entrada(
    motor: Motor,
    archivo: PathBuf,
    cuando: SystemTime,
    permitida: &Path,
    nombres: &HashMap<String, String>,
) -> Option<Entrada> {
    let (mut id, mut carpeta, mut titulo) = (None, None::<PathBuf>, None);
    if motor == Motor::Claude {
        id = Some(archivo.file_stem()?.to_str()?.to_owned());
    }
    for e in lineas(File::open(&archivo).ok()?.take(CABECERA)) {
        let meta = &e["payload"];
        if motor == Motor::Codex && id.is_none() {
            if e["type"] != "session_meta" || meta["source"].is_object() {
                return None; // los subagentes no son charlas
            }
            id = Some(meta["id"].as_str()?.to_owned());
        }
        if carpeta.is_none()
            && let Some(c) = e["cwd"].as_str().or(meta["cwd"].as_str())
        {
            let c = dunce::canonicalize(c).ok()?; // si la borraron, no se puede continuar
            if !c.starts_with(permitida) || e["isSidechain"] == true {
                return None;
            }
            carpeta = Some(c);
        }
        if let Some((Voz::Persona, t)) = mensaje(motor, &e) {
            titulo = Some(t);
            break;
        }
    }
    let (id, carpeta, primero) = (id?, carpeta?, titulo?);
    let puesto = if motor == Motor::Claude { titulo_claude(&archivo) } else { nombres.get(&id).cloned() };
    let titulo = para_ver(&puesto.unwrap_or(primero)).split_whitespace().collect::<Vec<_>>().join(" ");
    Some(Entrada { motor, id, carpeta, titulo: recortar(&titulo, 70), archivo, cuando })
}

/// Claude Code repite el título cada poco, así que está cerca del final.
fn titulo_claude(archivo: &Path) -> Option<String> {
    let (mut propio, mut automatico) = (None, None);
    for e in lineas(final_de(archivo, 256 << 10)?) {
        if let Some(t) = e["customTitle"].as_str() {
            propio = Some(t.to_owned());
        } else if let Some(t) = e["aiTitle"].as_str() {
            automatico = Some(t.to_owned());
        }
    }
    propio.or(automatico).filter(|t| !t.trim().is_empty())
}

fn final_de(archivo: &Path, n: u64) -> Option<File> {
    let mut f = File::open(archivo).ok()?;
    let largo = f.metadata().ok()?.len();
    f.seek(SeekFrom::Start(largo.saturating_sub(n))).ok()?; // la primera línea, cortada, no se entiende y se salta
    Some(f)
}

/// Lo que dijeron la persona o la IA, sin herramientas, avisos internos ni razonamientos.
fn mensaje(motor: Motor, e: &Value) -> Option<(Voz, String)> {
    let (voz, texto) = if motor == Motor::Codex {
        // Dos formatos: el antiguo lleva el texto en `message`; el nuevo, en los trozos de un `item`.
        let p = &e["payload"];
        let cosa = &p["item"];
        let voz = match (p["type"].as_str()?, cosa["type"].as_str().unwrap_or_default()) {
            ("user_message", _) | ("item_completed", "UserMessage") => Voz::Persona,
            ("agent_message", _) | ("item_completed", "AgentMessage") => Voz::Ia,
            _ => return None,
        };
        let trozos: Vec<_> = cosa["content"].as_array().into_iter().flatten().filter_map(|c| c["text"].as_str()).collect();
        let nuevo = trozos.join("\n");
        let t = p["message"].as_str().unwrap_or(&nuevo);
        (voz, t.rsplit_once("## My request for Codex:").map_or(t, |(_, t)| t).to_owned())
    } else {
        let voz = match e["type"].as_str()? {
            "user" => Voz::Persona,
            "assistant" => Voz::Ia,
            _ => return None,
        };
        if ["isMeta", "isSidechain", "isCompactSummary", "isApiErrorMessage"].iter().any(|c| e[c] == true) {
            return None;
        }
        let c = &e["message"]["content"];
        let trozos: Vec<&str> = match c.as_array() {
            Some(a) => a.iter().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect(),
            None => vec![c.as_str()?],
        };
        let utiles = trozos.into_iter().filter(|t| !t.starts_with('<') && !t.starts_with("[Request interrupted"));
        (voz, utiles.collect::<Vec<_>>().join("\n"))
    };
    let texto = texto.split_once(NOTA).map_or(&*texto, |(t, _)| t).trim();
    (!texto.is_empty() && !(voz == Voz::Persona && texto.starts_with('<'))).then(|| (voz, texto.to_owned()))
}

/// El final de la charla, listo para la pantalla y con las voces alternas.
pub fn transcripcion(casa: &Path, entrada: &Entrada) -> Vec<(Voz, String)> {
    // Las copias de Codex solo guardan lo nuevo y el identificador de la original.
    let mut archivos = vec![entrada.archivo.clone()];
    if entrada.motor == Motor::Codex {
        let todos = archivos_codex(casa);
        while archivos.len() < 6 {
            let Some(meta) = File::open(&archivos[0]).ok().and_then(|f| lineas(f).next()) else { break };
            let Some(id) = meta["payload"]["forked_from_id"].as_str().filter(|id| !id.is_empty()) else { break };
            let original = todos.iter().find(|a| a.file_stem().is_some_and(|n| n.to_string_lossy().ends_with(id)));
            let Some(original) = original.filter(|a| !archivos.contains(a)) else { break };
            archivos.insert(0, original.clone());
        }
    }
    let mut todo: Vec<(Voz, String)> = Vec::new();
    for e in archivos.iter().filter_map(|a| final_de(a, COLA)).flat_map(lineas) {
        let Some((voz, texto)) = mensaje(entrada.motor, &e) else { continue };
        let texto = recortar(&para_ver(&texto), MAX_MENSAJE);
        match todo.last_mut() {
            Some((v, t)) if *v == voz && t.ends_with(&texto) => {} // repetido en los dos formatos
            Some((v, t)) if *v == voz => *t = format!("{t}\n{texto}"),
            _ => todo.push((voz, texto)),
        }
    }
    let mut total = 0;
    let caben = todo.iter().rev().take_while(|(_, t)| {
        total += t.len();
        total <= MAX_CHARLA
    });
    let n = caben.count().max(1).min(todo.len());
    let mut ultimos = todo.split_off(todo.len() - n);
    for (_, t) in &mut ultimos {
        if t.len() > MAX_CHARLA {
            *t = format!("...{}", &t[t.ceil_char_boundary(t.len() - MAX_CHARLA + 3)..]); // interesa el final
        }
    }
    ultimos
}

impl Entrada {
    /// Como viaja a la consola: motor, identificador, cuándo, carpeta y título.
    pub fn trama(&self, idioma: Idioma) -> Vec<u8> {
        let carpeta = self.carpeta.file_name().unwrap_or_default().to_string_lossy();
        let carpeta = recortar(&para_ver(&carpeta), 24);
        let textos = [&self.id, &hace(self.cuando, idioma), &carpeta, &self.titulo];
        let mut t = vec![self.motor.letra()];
        for x in textos {
            t.extend(x.as_bytes());
            t.push(0);
        }
        t
    }
}

fn hace(t: SystemTime, idioma: Idioma) -> String {
    let min = t.elapsed().unwrap_or_default().as_secs() / 60;
    match min {
        0 => idioma.di("ahora", "now", "今").into(),
        1..60 => format!("{min}{}", idioma.di(" min", " min", "分前")),
        60..1440 => format!("{}{}", min / 60, idioma.di(" h", " h", "時間前")),
        1440..2880 => idioma.di("ayer", "yesterday", "昨日").into(),
        _ => format!("{}{}", min / 1440, idioma.di(" días", " days", "日前")),
    }
}

fn recortar(t: &str, max: usize) -> String {
    if t.len() <= max { t.to_owned() } else { format!("{}...", t[..t.floor_char_boundary(max - 3)].trim_end()) }
}

/// Deja solo lo que la letra de la consola sabe dibujar.
pub fn para_pantalla(t: &str) -> String {
    static LETRAS: LazyLock<HashSet<char>> = LazyLock::new(|| {
        include_str!("../../playdate/Source/fuentes/Orbot.fnt")
            .lines()
            .filter_map(|l| l.split_once(char::is_whitespace))
            .filter(|(c, _)| c.chars().count() == 1)
            .filter_map(|(c, _)| c.chars().next())
            .chain([' ', '\n'])
            .collect()
    });
    let mut s = String::with_capacity(t.len());
    for c in t.chars() {
        match c {
            c if LETRAS.contains(&c) => s.push(c),
            '\t' | '\u{a0}' | '\u{202f}' => s.push(' '),
            '“' | '”' | '„' => s.push('"'),
            '‘' | '’' => s.push('\''),
            '…' => s.push_str("..."),
            '→' | '⇒' => s.push_str("->"),
            '\u{2010}'..='\u{2015}' | '−' => s.push('-'),
            _ => {}
        }
    }
    s
}

fn para_ver(t: &str) -> String {
    let t = t.replace("**", "").replace('`', "");
    let t: Vec<_> = t.lines().map(|l| l.trim_start_matches('#').trim_end()).filter(|l| !l.is_empty()).collect();
    para_pantalla(&t.join("\n"))
}

/// Qué charlas empezó Orbot: esas se continúan tal cual; las demás, en una copia.
pub struct Propias {
    archivo: PathBuf,
    ids: Mutex<BTreeSet<String>>,
}

impl Propias {
    pub fn abrir(datos: &Path) -> Self {
        let archivo = datos.join("charlas.json");
        let ids = fs::read(&archivo).ok().and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or_default();
        Self { archivo, ids: Mutex::new(ids) }
    }

    pub fn es(&self, id: &str) -> bool {
        self.ids.lock().unwrap().contains(id)
    }

    pub fn apuntar(&self, id: &str) -> Result<()> {
        let mut ids = self.ids.lock().unwrap();
        if ids.insert(id.to_owned()) {
            fs::write(&self.archivo, serde_json::to_vec(&*ids)?)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use serde_json::json;

    fn escribir(a: &Path, lineas: &[Value]) {
        fs::create_dir_all(a.parent().unwrap()).unwrap();
        fs::write(a, lineas.iter().map(|l| format!("{l}\n")).collect::<String>()).unwrap();
    }

    #[test]
    fn reune_las_charlas_de_los_dos_y_solo_de_la_carpeta() {
        let dir = tempfile::tempdir().unwrap();
        let casa = dir.path().canonicalize().unwrap();
        let (dentro, fuera) = (casa.join("codigo/web"), casa.join("secretos"));
        fs::create_dir_all(&dentro).unwrap();
        fs::create_dir_all(&fuera).unwrap();
        let claude = |cwd: &Path, texto: &str| {
            vec![
                json!({"type":"user","isMeta":true,"cwd":cwd,"message":{"role":"user","content":"interno"}}),
                json!({"type":"user","cwd":cwd,"message":{"role":"user","content":"<command-name>/x</command-name>"}}),
                json!({"type":"user","cwd":cwd,"message":{"role":"user","content":texto}}),
                json!({"type":"assistant","message":{"role":"assistant","content":[{"type":"thinking","thinking":"mmm"},{"type":"text","text":"**Voy** 👋"}]}}),
                json!({"type":"user","message":{"role":"user","content":[{"type":"tool_result","content":"archivo"}]}}),
                json!({"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"Hecho…"}]}}),
            ]
        };
        escribir(&casa.join(".claude/projects/a/uno.jsonl"), &claude(&dentro, "Arregla el menú"));
        escribir(&casa.join(".claude/projects/b/dos.jsonl"), &claude(&fuera, "No debe salir"));
        let codex = |id: &str, origen: Value| {
            vec![
                json!({"type":"session_meta","payload":{"id":id,"cwd":dentro,"source":origen}}),
                json!({"type":"event_msg","payload":{"type":"user_message","message":"Contexto\n## My request for Codex:\nHola\n\n<orbot>Habla</orbot>"}}),
                json!({"type":"event_msg","payload":{"type":"agent_message","message":"Buenas"}}),
            ]
        };
        escribir(&casa.join(".codex/sessions/2026/12/16/r1.jsonl"), &codex("tres", json!("cli")));
        escribir(&casa.join(".codex/sessions/2026/12/16/r2.jsonl"), &codex("cuatro", json!({"subagent":"review"})));
        escribir(&casa.join(".codex/session_index.jsonl"), &[json!({"id":"tres","thread_name":"Saludo"})]);

        let mut l = listar(&casa, &casa.join("codigo"));
        l.sort_by_key(|e| e.id.clone());
        let v: Vec<_> = l.iter().map(|e| (e.id.as_str(), e.titulo.as_str())).collect();
        assert_eq!(v, [("tres", "Saludo"), ("uno", "Arregla el menú")]);
        assert_eq!(transcripcion(&casa, &l[0]), [(Voz::Persona, "Hola".into()), (Voz::Ia, "Buenas".into())]);
        assert_eq!(
            transcripcion(&casa, &l[1]),
            [(Voz::Persona, "Arregla el menú".into()), (Voz::Ia, "Voy \nHecho…".into())]
        );
    }

    #[test]
    fn las_copias_de_codex_incluyen_lo_anterior() {
        let dir = tempfile::tempdir().unwrap();
        let casa = dir.path().canonicalize().unwrap();
        let dia = casa.join(".codex/sessions/2026/12/16");
        let dice = |tipo: &str, t: &str| json!({"type":"event_msg","payload":{"type":"item_completed","item":{"type":tipo,"content":[{"text":t}]}}});
        let meta = |id: &str, de: Value| json!({"type":"session_meta","payload":{"id":id,"cwd":casa,"source":"exec","forked_from_id":de}});
        escribir(&dia.join("rollout-uno.jsonl"), &[meta("uno", Value::Null), dice("UserMessage", "Hola"), dice("AgentMessage", "Buenas")]);
        escribir(&dia.join("rollout-dos.jsonl"), &[meta("dos", json!("uno")), dice("UserMessage", "Sigue"), dice("AgentMessage", "Sigo")]);
        let l = listar(&casa, &casa);
        let dos = l.iter().find(|e| e.id == "dos").unwrap();
        let t: Vec<_> = transcripcion(&casa, dos).into_iter().map(|(_, t)| t).collect();
        assert_eq!(t, ["Hola", "Buenas", "Sigue", "Sigo"]);
    }

    /// Con el historial de verdad: `cargo test --release -- --ignored --nocapture`. Solo muestra recuentos.
    #[test]
    #[ignore]
    fn velocidad_con_el_historial_real() {
        let casa = PathBuf::from(std::env::var("HOME").unwrap());
        let t = std::time::Instant::now();
        let l = listar(&casa, &casa.join("Developer").canonicalize().unwrap());
        let codex = l.iter().filter(|e| e.motor == Motor::Codex).count();
        println!("{} charlas, {codex} de Codex, en {:?}", l.len(), t.elapsed());
        for e in &l {
            let t = std::time::Instant::now();
            let d = transcripcion(&casa, e);
            assert!(e.trama(Idioma::Ingles).len() < 200 && !e.titulo.is_empty());
            println!("{} mensajes, {} bytes, en {:?}", d.len(), d.iter().map(|(_, t)| t.len()).sum::<usize>(), t.elapsed());
        }
    }

    #[test]
    fn las_charlas_enormes_caben_en_la_consola() {
        let dir = tempfile::tempdir().unwrap();
        let archivo = dir.path().join("x.jsonl");
        let m: Vec<_> = (0..200)
            .map(|i| json!({"type": if i % 2 == 0 { "user" } else { "assistant" }, "message":{"content": "ñandú ".repeat(800)}}))
            .collect();
        escribir(&archivo, &m);
        let e = Entrada { motor: Motor::Claude, id: "x".into(), carpeta: "/".into(), titulo: "x".into(), archivo, cuando: SystemTime::now() };
        let t = transcripcion(dir.path(), &e);
        assert!(t.len() > 2 && t.iter().map(|(_, t)| t.len()).sum::<usize>() <= MAX_CHARLA);
    }
}
