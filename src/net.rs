//! I due pacchetti tra client e server del furetto:
//! - `FerretAsk` (client -> server): "che mantello ha il furetto numero X?" (il renderer non lo sa);
//! - `FerretInfo` (server -> client): mantello e, se c'e', l'evento da animare ("mangia" con l'oggetto,
//!   "idle2"). Lo stesso pacchetto risponde alla domanda e avvisa degli eventi chi sta vicino.
//!
//! Concetto Rust: `OnceLock<T>` e' una variabile globale che si scrive UNA volta sola (alla registrazione)
//! e poi si legge e basta: `get()` risponde `Option<&T>` (None se non e' ancora stata scritta).
use mod_api::*;
use std::sync::OnceLock;

#[derive(PayloadCodec, Clone, Debug)]
pub struct FerretAsk {
    pub id: i32,
}

#[derive(PayloadCodec, Clone, Debug)]
pub struct FerretInfo {
    pub id: i32,
    pub variant: u8,
    /// 0 = solo la variante, `live::EAT`, `live::IDLE2`.
    pub event: u8,
    /// L'oggetto mangiato (`minecraft:cooked_beef`), vuoto se non serve.
    pub item: String,
    /// 1 = seduto (sempre aggiornato).
    pub sit: u8,
}

static ASK: OnceLock<ToServer<FerretAsk>> = OnceLock::new();
static INFO: OnceLock<ToClient<FerretInfo>> = OnceLock::new();

pub fn register(r: &mut dyn Registrar) {
    let mut payloads = r.payload_handlers();
    let base = payloads.registrar("1");
    let mut view = base.optional();
    let _ = ASK.set(view.play_to_server_typed::<FerretAsk>(PayloadId("dfh_animals:ferret_ask".into()), on_ask));
    let _ = INFO.set(view.play_to_client_typed::<FerretInfo>(PayloadId("dfh_animals:ferret_info".into()), on_info));
}

/// Server: un client chiede di un furetto -> gli rispondo con la variante.
fn on_ask(v: FerretAsk, cx: &mut dyn IPayloadContext) -> Result<(), String> {
    let Ok(player) = cx.player() else { return Ok(()) };
    let Ok(host) = cx.server_host() else { return Ok(()) };
    if let Some(variant) = crate::ferret::variant_of(host, v.id as u32) {
        let sit = u8::from(crate::ferret::sitting(v.id as u32));
        send(host, player, &FerretInfo { id: v.id, variant, event: 0, item: String::new(), sit });
    }
    Ok(())
}

/// Client: arriva la variante o un evento.
fn on_info(v: FerretInfo, _cx: &mut dyn IPayloadContext) -> Result<(), String> {
    crate::live::on_info(v.id as u32, v.variant, v.event, v.item, v.sit != 0);
    Ok(())
}

/// Server: manda un `FerretInfo` a un giocatore.
pub fn send(host: &mut dyn ServerHost, player: PlayerRef, info: &FerretInfo) {
    if let Some(t) = INFO.get() {
        let _ = t.send(host, player, info);
    }
}

/// Client, a ogni tick: le domande in coda.
pub fn client_tick(host: &mut dyn ClientHost) {
    let Some(t) = ASK.get() else { return };
    for id in crate::live::take_asks() {
        let _ = t.send(host, &FerretAsk { id: id as i32 });
    }
}
