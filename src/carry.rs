//! Il furetto IN BRACCIO (Shift + clic destro a mani vuote, come la Carry On).
//!
//! SERVER
//! - Preso: il furetto sparisce dal mondo e i suoi dati (`/data get entity`) vanno nei dati persistenti
//!   del giocatore (restano anche se esce dal gioco); nella mano SINISTRA compare l'oggetto
//!   `dfh_animals:held_ferret_<mantello>`. Serve per due cose: tutti i client sanno chi tiene un furetto e di
//!   che colore (gli oggetti in mano si vedono da soli), e il gioco chiede la posa delle braccia solo per
//!   una mano che tiene qualcosa (`get_arm_pose`).
//! - Messo giu': clic destro su un blocco, il furetto torna dove si e' cliccato, girato verso il giocatore.
//! - Se l'oggetto non e' piu' nella mano sinistra (buttato, spostato, morto) o la mano destra prende
//!   qualcosa, il furetto salta giu' ai piedi del giocatore. Mai furetti persi o doppi: conta solo il
//!   record nei dati persistenti, l'oggetto e' solo "il disegno".
//!
//! CLIENT
//! - Terza persona: posa delle braccia tutte e due in avanti (posa registrata `dfh_animals:carry_ferret`) e
//!   il furetto disegnato davanti al petto con l'animazione `Ferret_Carryon`, le zampe davanti sopra
//!   le braccia, girato verso il giocatore.
//! - Prima persona: il furetto davanti, il muso verso di te, e il braccio destro sotto di lui.
//!
//! Concetto Rust: `OnceLock<CustomArmPose>` tiene il "gettone" della posa che il gioco ci da' alla
//! registrazione; dopo lo leggiamo da ogni hook senza poterlo cambiare per sbaglio.
use crate::mobanim::MobRenderer;
use crate::mobs;
use mod_api::*;
use std::sync::{Mutex, OnceLock};

/// Gli oggetti "furetto in braccio": uno per mantello, nello stesso ordine di `ferret::VARIANTS`.
const HELD_PREFIX: &str = "dfh_animals:held_ferret_";
/// La chiave nei dati persistenti del giocatore.
const KEY: &str = "dfh_animals_carried_ferret";

/// Il renderer del furetto per disegnarlo in braccio (stesso modello e mantelli del mob).
static RENDER: MobRenderer = MobRenderer { model: &mobs::ferret::MODEL, variants: &crate::FERRET_TEXTURES };
static POSE: OnceLock<CustomArmPose> = OnceLock::new();

enum Job {
    Pick { player: u128, ferret: u32 },
    Place { player: u128, at: [f64; 3] },
}

#[derive(Default)]
struct State {
    jobs: Vec<Job>,
    /// Chi tiene un furetto adesso (giocatori collegati): pochi, controllati a ogni tick.
    carriers: Vec<u128>,
}

static STATE: Mutex<State> = Mutex::new(State { jobs: Vec::new(), carriers: Vec::new() });

fn variant_name(v: u8) -> &'static str {
    crate::ferret::VARIANTS.get(v as usize).map_or("sable", |x| x.0)
}

/// Il mantello di un oggetto "furetto in braccio" (None se non lo e').
fn held_variant(id: &str) -> Option<u8> {
    let name = id.strip_prefix(HELD_PREFIX)?;
    crate::ferret::VARIANTS.iter().position(|v| v.0 == name).map(|i| i as u8)
}

fn is_empty(host: &dyn Host, stack: Option<ItemStack>) -> bool {
    stack.is_none_or(|s| s.item().id(host) == "minecraft:air")
}

fn run(host: &mut dyn ServerHost, line: &str) {
    let _ = host.commands().run_command(line);
}

// ================================================================= server

/// Registra la posa delle braccia (client e server la registrano uguale: e' solo un numero).
pub fn register(r: &mut dyn Registrar) {
    let _ = POSE.set(r.register_arm_pose("dfh_animals:carry_ferret", true, true));
}

/// `entity_interact_specific`: Shift + clic destro a mani vuote su un furetto (selvatico o tuo) = in
/// braccio. `true` = clic preso (il resto della mod e la Carry On non lo vedono).
pub fn interact(host: &mut dyn ServerHost, event: &EntityInteractSpecificEvent<'_>) -> bool {
    if event.kind != crate::ferret::FERRET {
        return false;
    }
    let Some(player) = host.players().acting_player() else { return false };
    let me = player.uuid();
    if let Ok(st) = STATE.lock()
        && (st.carriers.contains(&me) || st.jobs.iter().any(|j| matches!(j, Job::Pick { player, .. } if *player == me)))
    {
        return true; // l'altra mano dello stesso clic, o ne ha gia' uno
    }
    let pe = player.entity();
    if pe.is_shift_key_down(host) != Some(true) {
        return false;
    }
    let Some(living) = host.living(pe) else { return false };
    let reader: &dyn ServerHost = &*host;
    if !is_empty(reader, living.hand_item(reader, Hand::Main)) || !is_empty(reader, living.hand_item(reader, Hand::Off)) {
        return false;
    }
    let Ok(id) = u32::try_from(event.entity) else { return false };
    let Some(e) = host.entity(id) else { return false };
    // il furetto di un altro resta dov'e'
    if host.living(e).and_then(|l| l.owner(host)).is_some_and(|o| o != me) {
        return false;
    }
    if let Ok(mut st) = STATE.lock() {
        st.jobs.push(Job::Pick { player: me, ferret: id });
    }
    true
}

/// `right_click_block` sul server: chi ha un furetto in braccio lo mette giu' li'. `true` = clic preso.
pub fn right_click_block(host: &mut dyn ServerHost, click: &BlockClick<'_>) -> bool {
    let Ok(mut st) = STATE.lock() else { return false };
    if !st.carriers.contains(&click.player) {
        return false;
    }
    if matches!(click.hand, Hand::Main) && !st.jobs.iter().any(|j| matches!(j, Job::Place { player, .. } if *player == click.player)) {
        // sul blocco cliccato, dal lato cliccato (quello verso il giocatore e' libero: lo vede)
        let f = click.hit.face;
        let p = [click.pos[0] + f[0], click.pos[1] + f[1], click.pos[2] + f[2]];
        st.jobs.push(Job::Place { player: click.player, at: [f64::from(p[0]) + 0.5, f64::from(p[1]), f64::from(p[2]) + 0.5] });
    }
    let _ = host;
    true
}

/// `player_logged_in`: chi era uscito col furetto in braccio lo ritrova.
pub fn logged_in(host: &mut dyn ServerHost, uuid: u128) {
    let Some(p) = host.player(uuid) else { return };
    if record(host, p).is_some()
        && let Ok(mut st) = STATE.lock()
        && !st.carriers.contains(&uuid)
    {
        st.carriers.push(uuid);
    }
}

/// `living_death` di un giocatore: il furetto salta giu' dove e' morto (l'oggetto sparisce prima che
/// cada l'inventario).
pub fn died(host: &mut dyn ServerHost, uuid: u128) {
    let carrying = STATE.lock().is_ok_and(|st| st.carriers.contains(&uuid));
    if carrying {
        release(host, uuid, None);
    }
}

/// Server, fine di ogni tick: prese e messe giu' in coda, poi i controlli su chi tiene un furetto.
pub fn tick(host: &mut dyn ServerHost) {
    let (jobs, carriers) = {
        let Ok(mut st) = STATE.lock() else { return };
        (std::mem::take(&mut st.jobs), st.carriers.clone())
    };
    for job in jobs {
        match job {
            Job::Pick { player, ferret } => pick(host, player, ferret),
            Job::Place { player, at } => release(host, player, Some(at)),
        }
    }
    for uuid in carriers {
        let Some(p) = host.player(uuid) else {
            // uscito: il record resta nei suoi dati, torna con `logged_in`
            if let Ok(mut st) = STATE.lock() {
                st.carriers.retain(|c| *c != uuid);
            }
            continue;
        };
        let Some(living) = host.living(p.entity()) else { continue };
        let reader: &dyn ServerHost = &*host;
        let off_ok = living.hand_item(reader, Hand::Off).is_some_and(|s| held_variant(&s.item().id(reader)).is_some());
        let main_ok = is_empty(reader, living.hand_item(reader, Hand::Main));
        if !off_ok || !main_ok {
            release(host, uuid, None);
        }
    }
}

fn record(host: &dyn ServerHost, p: PlayerRef) -> Option<Compound> {
    match p.persistent_data(host)?.get(&KEY.into()) {
        Some(Tag::Compound(c)) => Some(c.clone()),
        _ => None,
    }
}

fn set_record(host: &mut dyn ServerHost, p: PlayerRef, rec: Option<Compound>) {
    let mut data = p.persistent_data(host).unwrap_or_default();
    match rec {
        Some(c) => {
            data.insert(KEY.into(), Tag::Compound(c));
        }
        None => {
            data.remove(&KEY.into());
        }
    }
    let _ = p.set_persistent_data(host, data);
}

fn pick(host: &mut dyn ServerHost, uuid: u128, id: u32) {
    let Some(p) = host.player(uuid) else { return };
    let Some(e) = host.entity(id) else { return };
    let Some(living) = host.living(p.entity()) else { return };
    let reader: &dyn ServerHost = &*host;
    if !is_empty(reader, living.hand_item(reader, Hand::Main)) || !is_empty(reader, living.hand_item(reader, Hand::Off)) {
        return;
    }
    let variant = crate::ferret::variant_of(host, id).unwrap_or(1);
    let Some(key) = Identifier::parse(&format!("{HELD_PREFIX}{}", variant_name(variant))).ok().and_then(|i| host.item_key(&i)) else { return };
    e.detach_leash(host, true);
    e.eject_passengers(host);
    e.stop_riding(host);
    let Some(mut data) = e.nbt(host) else { return };
    for k in ["Passengers", "leash", "Leash", "Pos", "Motion", "UUID", "FallDistance", "fall_distance"] {
        data.remove(&(*k).into());
    }
    // messo giu' sta in piedi
    data.insert("Sitting".into(), Tag::Byte(0));
    if !e.remove(host, RemovalReason::Discarded) {
        return;
    }
    let mut rec = Compound::new();
    rec.insert("entity".into(), Tag::Compound(data));
    set_record(host, p, Some(rec));
    let _ = living.set_hand_item(host, Hand::Off, Some(ItemStack::of(key)));
    p.entity().play_sound(host, "minecraft:entity.item.pickup", 0.6, 0.7);
    if let Ok(mut st) = STATE.lock()
        && !st.carriers.contains(&uuid)
    {
        st.carriers.push(uuid);
    }
}

/// Rimette il furetto nel mondo: in `at` (clic su un blocco) o ai piedi del giocatore. Toglie gli oggetti
/// "furetto in braccio" dall'inventario e il record.
fn release(host: &mut dyn ServerHost, uuid: u128, at: Option<[f64; 3]>) {
    if let Ok(mut st) = STATE.lock() {
        st.carriers.retain(|c| *c != uuid);
    }
    let Some(p) = host.player(uuid) else { return };
    let pe = p.entity();
    // l'oggetto via: dalla mano sinistra e (se l'ha spostato) dal resto dell'inventario
    if let Some(living) = host.living(pe) {
        let reader: &dyn ServerHost = &*host;
        if living.hand_item(reader, Hand::Off).is_some_and(|s| held_variant(&s.item().id(reader)).is_some()) {
            let _ = living.set_hand_item(host, Hand::Off, None);
        }
    }
    for (name, _) in crate::ferret::VARIANTS {
        run(host, &format!("clear {} {HELD_PREFIX}{name}", uuid_text(uuid)));
    }
    let Some(rec) = record(host, p) else { return };
    set_record(host, p, None);
    let (Some(feet), Some(dim)) = (pe.position(host), p.dimension(host)) else { return };
    let at = at.unwrap_or(feet);
    let mut data = match rec.get(&"entity".into()) {
        Some(Tag::Compound(c)) => c.clone(),
        _ => Compound::new(),
    };
    // girato verso il giocatore
    let yaw = ((feet[2] - at[2]).atan2(feet[0] - at[0]).to_degrees() - 90.0) as f32;
    data.insert("Rotation".into(), Tag::List(vec![Tag::Float(yaw.to_bits()), Tag::Float(0f32.to_bits())]));
    if host.summon(&dim.to_string(), crate::ferret::FERRET, at, data).is_some() {
        pe.play_sound(host, "minecraft:entity.item.pickup", 0.5, 0.5);
    }
}

/// UUID nella forma dei comandi.
fn uuid_text(u: u128) -> String {
    let h = format!("{u:032x}");
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

// ================================================================= client

/// Il furetto che tiene il giocatore `entity` (mantello), dall'oggetto nella sua mano sinistra.
fn carried_by(host: &dyn ClientHost, entity: u32) -> Option<u8> {
    let living = host.entity(entity).and_then(|e| host.living(e))?;
    let stack = living.hand_item(host, Hand::Off)?;
    held_variant(&stack.item().id(host))
}

/// Chi tiene un furetto secondo la posa delle braccia: (id, mantello, millisecondi).
static SEEN: Mutex<Vec<(u32, u8, u64)>> = Mutex::new(Vec::new());

/// `get_arm_pose`: le braccia per l'oggetto "furetto in braccio".
pub fn arm_pose(host: &dyn ClientHost, event: &GetArmPoseEvent<'_>) -> Option<ArmPose> {
    let variant = held_variant(&event.stack.item().id(host))?;
    // Ce lo segniamo: per gli ALTRI giocatori `hand_item` sul client non risponde, la posa si'
    // (il gioco la chiede con l'oggetto in mano, appena prima di disegnare il giocatore).
    if let Ok(mut seen) = SEEN.lock() {
        let now = host.millis();
        seen.retain(|(id, _, at)| *id != event.entity_id && now.saturating_sub(*at) < 1000);
        seen.push((event.entity_id, variant, now));
    }
    POSE.get().map(|t| ArmPose::Custom(*t))
}

/// `arm_pose_transform`: tutte e due le braccia in avanti, 30 gradi sotto l'orizzontale, un po' verso il
/// centro (le mani sotto le ascelle del furetto).
pub fn arm_angles(event: &mut ArmPoseTransformEvent<'_>) {
    if POSE.get() != Some(&event.pose) {
        return;
    }
    const PITCH: f32 = -1.05; // ~60 gradi dal basso
    const IN: f32 = 0.28; // ~16 gradi verso il centro
    event.angles.right = [PITCH, -IN, 0.0];
    event.angles.left = [PITCH, IN, 0.0];
}

/// Il tempo dell'animazione in braccio (secondi).
fn anim_time(game_time: i64, partial: f32) -> f32 {
    ((game_time % 100_000) as f32 + partial) / 20.0
}

/// Terza persona: il furetto davanti al petto. `draw` e' ai piedi del giocatore, +z davanti, +y su.
/// Nell'animazione Ferret_Carryon il furetto e' in piedi con le zampe davanti aperte di lato, a ~17 pixel
/// da terra: le appoggiamo sugli avambracci (a ~19 pixel, 7 pixel davanti al giocatore).
pub fn draw_third_person(host: &dyn ClientHost, event: &mut RenderPlayerPostEvent<'_>) {
    let now = host.millis();
    let seen = SEEN.lock().ok().and_then(|s| s.iter().find(|(id, _, at)| *id == event.player.id && now.saturating_sub(*at) < 250).map(|(_, v, _)| *v));
    let Some(variant) = carried_by(host, event.player.id).or(seen) else { return };
    let draw = &mut *event.draw;
    let t = anim_time(draw.game_time(), event.player.partial);
    draw.push();
    draw.translate([0.0, 0.0, 7.0 / 16.0]);
    // muso verso -Z = verso il giocatore
    RENDER.draw_posed(draw, mobs::ferret::MODEL.carry, t, Some(variant));
    draw.pop();
}

/// Prima persona. Mano sinistra (l'oggetto): al suo posto il furetto, muso verso di te. Mano destra
/// (vuota): il braccio spostato sotto il furetto.
pub fn draw_first_person(host: &dyn ClientHost, event: &mut RenderHandEvent<'_, '_>) -> Flow {
    let me = event.render.player_entity_id as u32;
    match event.render.hand {
        Hand::Off => {
            let Some(variant) = event.render.stack.and_then(|s| held_variant(&s.item().id(host))) else { return Flow::Continue };
            let draw = &mut *event.draw;
            let t = anim_time(draw.game_time(), event.render.partial);
            draw.push();
            // un po' piu' piccolo e lontano: la testa appena sotto il centro dello schermo
            draw.translate([0.0, -1.25, -1.05]);
            draw.scale([0.75; 3]);
            draw.rotate_about([0.0, 1.0, 0.0], 180.0, [0.0; 3]);
            RENDER.draw_posed(draw, mobs::ferret::MODEL.carry, t, Some(variant));
            draw.pop();
            event.cancelled = true;
            Flow::Cancel
        }
        Hand::Main => {
            if event.render.stack.is_some() || carried_by(host, me).is_none() {
                return Flow::Continue;
            }
            // il braccio destro (vuoto) avanti e verso il centro, sotto il furetto
            event.render.translation = [-0.14, 0.08, -0.12];
            event.render.rotation = [0.0, 18.0, 0.0];
            Flow::Continue
        }
    }
}

/// Il giocatore di questa finestra tiene un furetto? (niente rotellina, niente uso dei blocchi)
pub fn local_carrying(host: &dyn ClientHost) -> bool {
    host.local_player().map(|p| p.entity().id()).is_some_and(|id| carried_by(host, id).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn held_items_name_every_coat() {
        for (i, (name, _)) in crate::ferret::VARIANTS.iter().enumerate() {
            assert_eq!(held_variant(&format!("{HELD_PREFIX}{name}")), Some(i as u8));
        }
        assert_eq!(held_variant("dfh_animals:ferret_spawn_egg"), None);
    }
}
