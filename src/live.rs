//! Lato CLIENT: quello che il renderer non puo' sapere da solo e gli manda il server (`net.rs`):
//! la variante (il mantello) di ogni furetto e l'evento in corso ("mangia" con l'oggetto, "idle2").
//! Il renderer chiede `lookup(id)` a ogni fotogramma; un furetto mai visto finisce nella coda `ASK`
//! e `client_tick` chiede al server di lui (una volta, poi di nuovo dopo 5 secondi se non risponde).
//!
//! Concetto Rust: `Option<(u8, f32, String)>` = "forse c'e' un evento": `None` se non c'e', altrimenti
//! la tupla con tipo, secondi passati e oggetto. Chi lo legge DEVE gestire i due casi (`if let Some`).
use std::sync::Mutex;

/// Evento "mangia" (con l'oggetto in zampa e poi in bocca).
pub const EAT: u8 = 1;
/// Evento "seconda idle".
pub const IDLE2: u8 = 2;
/// Evento "si e' appena seduto o alzato" (il nuovo stato e' nel campo `sit` del pacchetto): si anima.
pub const SIT: u8 = 3;

struct Live {
    id: u32,
    variant: Option<u8>,
    /// Quando ho chiesto al server (tempo di gioco in tick), per richiedere se non risponde.
    asked_at: i64,
    /// Ultimo fotogramma in cui l'ho disegnato (per buttare via quelli spariti).
    seen_at: i64,
    event: u8,
    /// Eta' del mob (tick) al primo fotogramma dopo l'evento: il tempo dell'evento parte da li'.
    start: Option<f32>,
    item: String,
    /// Seduto (dal server).
    sitting: bool,
    /// Eta' del mob (tick) al primo fotogramma dopo che si e' seduto/alzato; None = da prendere.
    sit_start: Option<f32>,
    /// Lo stato e' arrivato come risposta (non e' appena cambiato): niente animazione, gia' alla fine.
    sit_done: bool,
}

static LIVE: Mutex<Vec<Live>> = Mutex::new(Vec::new());
/// Furetti di cui chiedere la variante al server (li manda `client_tick`).
static ASK: Mutex<Vec<u32>> = Mutex::new(Vec::new());

/// Quello che serve al renderer in questo fotogramma.
pub struct Frame {
    pub variant: Option<u8>,
    /// (tipo, secondi dall'inizio, oggetto)
    pub event: Option<(u8, f32, String)>,
    /// (seduto, secondi da quando si e' seduto o alzato); None = mai seduto.
    pub sit: Option<(bool, f32)>,
}

/// Dal renderer: variante ed evento del mob `id` (eta' `age` in tick, `now` tempo di gioco).
pub fn lookup(id: u32, age: f32, now: i64) -> Frame {
    let Ok(mut list) = LIVE.lock() else { return Frame { variant: None, event: None, sit: None } };
    let i = match list.iter().position(|l| l.id == id) {
        Some(i) => i,
        None => {
            // pulizia: via quelli non disegnati da 30 secondi (morti, lontani, altro mondo)
            if list.len() > 64 {
                list.retain(|l| (now - l.seen_at).abs() < 600);
            }
            list.push(Live { id, variant: None, asked_at: now, seen_at: now, event: 0, start: None, item: String::new(), sitting: false, sit_start: None, sit_done: true });
            ask(id);
            list.len() - 1
        }
    };
    let l = &mut list[i];
    l.seen_at = now;
    if l.variant.is_none() && (now - l.asked_at).abs() > 100 {
        l.asked_at = now;
        ask(id);
    }
    let event = if l.event != 0 {
        let start = *l.start.get_or_insert(age);
        let t = (age - start) / 20.0;
        // finito (o il mob e' "ringiovanito": un altro mob con lo stesso numero) -> niente piu' evento
        if !(0.0..12.0).contains(&t) {
            l.event = 0;
            None
        } else {
            Some((l.event, t, l.item.clone()))
        }
    } else {
        None
    };
    // seduto: il tempo parte dal primo fotogramma dopo il cambio (come gli eventi)
    let sit = if l.sit_done {
        l.sitting.then_some((true, 1000.0))
    } else {
        let start = *l.sit_start.get_or_insert(age);
        let t = ((age - start) / 20.0).max(0.0);
        Some((l.sitting, if (0.0..600.0).contains(&(age - start)) { t } else { 1000.0 }))
    };
    Frame { variant: l.variant, event, sit }
}

fn ask(id: u32) {
    if let Ok(mut q) = ASK.lock()
        && !q.contains(&id)
    {
        q.push(id);
    }
}

/// Da `client_tick`: le domande da mandare al server (svuota la coda).
pub fn take_asks() -> Vec<u32> {
    ASK.lock().map(|mut q| std::mem::take(&mut *q)).unwrap_or_default()
}

/// Dal pacchetto del server: variante e (se c'e') un evento nuovo.
pub fn on_info(id: u32, variant: u8, event: u8, item: String, sitting: bool) {
    let Ok(mut list) = LIVE.lock() else { return };
    let i = match list.iter().position(|l| l.id == id) {
        Some(i) => i,
        None => {
            list.push(Live { id, variant: None, asked_at: 0, seen_at: 0, event: 0, start: None, item: String::new(), sitting: false, sit_start: None, sit_done: true });
            list.len() - 1
        }
    };
    let l = &mut list[i];
    l.variant = Some(variant);
    if event == SIT {
        // appena cambiato: si anima da adesso
        l.sitting = sitting;
        l.sit_start = None;
        l.sit_done = false;
        return;
    }
    if l.sitting != sitting {
        // stato saputo dopo (risposta, furetto appena visto): subito nella posa finale
        l.sitting = sitting;
        l.sit_done = true;
    }
    if event != 0 {
        l.event = event;
        l.start = None;
        l.item = item;
    }
}

/// Si esce dal mondo: i numeri delle entita' del prossimo mondo sono altri.
pub fn reset() {
    if let Ok(mut l) = LIVE.lock() {
        l.clear();
    }
    if let Ok(mut q) = ASK.lock() {
        q.clear();
    }
}
