//! Il furetto, lato SERVER: cervello, cibo, addomesticamento, "Gargamella", suoni, mantelli.
//!
//! - Cervello (goal vanilla): galleggia, scappa quando lo colpiscono (corre: animazione Run), segue chi ha
//!   la carne in mano, passeggia, guarda; caccia SOLO i conigli. Da addomesticato tiene i goal del gatto
//!   "siediti" e "segui il padrone". I creeper lo evitano come evitano i gatti.
//! - Cibo (clic destro con qualcosa da mangiare): lo mangia in 2,7 s (animazione + suoni a pezzi), poi:
//!   * carne o pesce, selvatico: 1 su 3 si addomestica (cuori + idle2), se no fumo;
//!   * carne o pesce, addomesticato (al massimo ogni 2 minuti, in silenzio): cuori, saturazione piena a chi
//!     glielo da' e 20% di Rigenerazione I per 3 minuti (senza particelle);
//!   * altro cibo: particelle arrabbiate (villager) e Veleno I per 5 s al furetto.
//! - Chiamato "Gargamella": attacca chiunque gli capiti vicino, tranne il padrone.
//! - Mantello (variante): scelto a caso alla nascita e salvato in un tag dell'entita' (`dfh_ferret_v<n>`).
//! Niente scritte: solo animaletto.
//!
//! Concetto Rust: `std::mem::take(&mut lista)` "prende" la lista lasciandone una vuota al suo posto: cosi'
//! il lucchetto (`Mutex`) resta chiuso il meno possibile e lavoro sulla mia copia senza tenerlo bloccato.
use crate::live::{EAT, IDLE2, SIT};
use crate::net::{self, FerretInfo};
use mod_api::*;
use std::sync::Mutex;

pub const FERRET: &str = "dfh_animals:ferret";
const CREEPER: &str = "minecraft:creeper";

/// Mantelli e quanto sono comuni (peso). L'ordine e' l'indice che il client usa per la texture.
pub const VARIANTS: [(&str, u32); 6] = [("white", 15), ("sable", 30), ("cinnamon", 15), ("panda", 12), ("albino", 10), ("chocolate", 18)];
const VARIANT_TAG: &str = "dfh_ferret_v";

/// Carne e pesce (addomesticano e lo rendono felice).
const MEAT: [&str; 16] = [
    "minecraft:beef", "minecraft:cooked_beef", "minecraft:porkchop", "minecraft:cooked_porkchop",
    "minecraft:chicken", "minecraft:cooked_chicken", "minecraft:mutton", "minecraft:cooked_mutton",
    "minecraft:rabbit", "minecraft:cooked_rabbit", "minecraft:rotten_flesh", "minecraft:cod",
    "minecraft:cooked_cod", "minecraft:salmon", "minecraft:cooked_salmon", "minecraft:tropical_fish",
];
/// Il resto del cibo vanilla: lo mangia, ma gli fa male.
const OTHER_FOOD: [&str; 24] = [
    "minecraft:apple", "minecraft:golden_apple", "minecraft:enchanted_golden_apple", "minecraft:bread",
    "minecraft:carrot", "minecraft:golden_carrot", "minecraft:potato", "minecraft:baked_potato",
    "minecraft:poisonous_potato", "minecraft:beetroot", "minecraft:beetroot_soup", "minecraft:mushroom_stew",
    "minecraft:rabbit_stew", "minecraft:suspicious_stew", "minecraft:melon_slice", "minecraft:sweet_berries",
    "minecraft:glow_berries", "minecraft:cookie", "minecraft:pumpkin_pie", "minecraft:dried_kelp",
    "minecraft:chorus_fruit", "minecraft:honey_bottle", "minecraft:spider_eye", "minecraft:pufferfish",
];

/// Tempi in tick (20 = 1 secondo).
const EAT_TICKS: u64 = 54; // 2,7 s: l'oggetto sparisce quando rimette giu' le zampe (qui arriva l'effetto)
const EAT_HOLD: u64 = 82; // 4,07 s: fine di Ferret_EatingFood, fino ad allora sta fermo
const EAT_SOUNDS: [u64; 4] = [24, 30, 37, 44]; // morsi veloci mentre ce l'ha in bocca
const FEED_COOLDOWN: u64 = 300; // 15 secondi
const IDLE2_EVERY: (u64, u64) = (1400, 2000); // 70-100 s
const SOUND_EVERY: (u64, u64) = (300, 700); // 15-35 s (i cani ogni ~6 s)
const GARGAMELLA: &str = "Gargamella";

#[derive(Clone, Copy)]
struct Eat {
    start: u64,
    /// Effetto gia' dato (a 2,7 s): l'animazione continua fino a `EAT_HOLD`.
    fed: bool,
    meat: bool,
    player: u128,
}

struct Ferret {
    id: u32,
    next_idle2: u64,
    next_sound: u64,
    /// Da quando si puo' nutrire di nuovo (addomesticato).
    feed_at: u64,
    eat: Option<Eat>,
    /// Il cervello messo: None = ancora nessuno, Some(true) = quello di Gargamella.
    garg: Option<bool>,
    /// Seduto (ordine del padrone, salvato dal gioco come `Sitting`).
    sitting: bool,
    /// Appena addomesticato: idle2 quando finisce di mangiare (non sopra il pasto).
    idle2_after_eat: bool,
}

#[derive(Default)]
struct State {
    tick: u64,
    rng: u64,
    ferrets: Vec<Ferret>,
    new: Vec<u32>,
    creepers: Vec<u32>,
    /// L'ultimo clic gestito (furetto, tick): l'hook scatta una volta per mano.
    last_click: (u32, u64),
}

static STATE: Mutex<State> = Mutex::new(State { tick: 0, rng: 0x9E37_79B9_7F4A_7C15, ferrets: Vec::new(), new: Vec::new(), creepers: Vec::new(), last_click: (0, 0) });

/// Numero a caso in `lo..=hi` (splitmix64: veloce, niente librerie). Mescola anche il tick e gli UUID dei
/// furetti visti (`stir`): cosi' ogni partita ha numeri diversi.
fn rand(st: &mut State, lo: u64, hi: u64) -> u64 {
    st.rng = st.rng.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = st.rng ^ st.tick.wrapping_mul(0xD6E8_FEB8_6659_FD93);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    lo + z % (hi - lo + 1)
}

/// Aggiunge un po' di "caso vero" (un UUID) al generatore.
fn stir(st: &mut State, uuid: u128) {
    st.rng ^= (uuid as u64) ^ ((uuid >> 64) as u64);
}

// ------------------------------------------------------------------ hook

/// Quanti furetti nuovi e creeper sistemare al massimo in un tick (gli altri aspettano il tick dopo).
const FERRETS_PER_TICK: usize = 2;
const CREEPERS_PER_TICK: usize = 4;

/// Toglie dalla coda i primi `n` (al massimo) e li restituisce.
fn take_some(queue: &mut Vec<u32>, n: usize) -> Vec<u32> {
    let n = n.min(queue.len());
    queue.drain(..n).collect()
}

/// `entity_join_level`: furetti (cervello, mantello) e creeper (li evitano) da sistemare a fine tick.
pub fn joined(entity: u32, kind: &str) {
    let Ok(mut st) = STATE.lock() else { return };
    if kind == FERRET {
        st.new.push(entity);
    } else if kind == CREEPER {
        st.creepers.push(entity);
    }
}

/// `entity_leave_level`: lo scordo (tornera' con `joined`).
pub fn left(entity: u32) {
    if let Ok(mut st) = STATE.lock() {
        st.ferrets.retain(|f| f.id != entity);
    }
}

/// Server, fine di ogni tick.
pub fn tick(host: &mut dyn ServerHost) {
    let (now, fresh, creepers, mut ferrets) = {
        let Ok(mut st) = STATE.lock() else { return };
        st.tick += 1;
        // Poco lavoro per tick: al caricamento del mondo arrivano decine di furetti e creeper insieme e
        // sistemarli tutti in un colpo supera i 100 ms che Horizon concede (e la mod viene spenta).
        let fresh = take_some(&mut st.new, FERRETS_PER_TICK);
        let creepers = take_some(&mut st.creepers, CREEPERS_PER_TICK);
        (st.tick, fresh, creepers, std::mem::take(&mut st.ferrets))
    };
    for id in creepers {
        if let Some(mob) = host.entity(id).and_then(|e| host.mob(e)) {
            let avoid = GoalSpec::AvoidEntity { what: MobFilter::Species(vec![FERRET.into()]), max_dist: 6.0, walk: 1.0, sprint: 1.2 };
            mob.add_goal(host, 3, &avoid);
        }
    }
    for id in fresh {
        if ferrets.iter().any(|f| f.id == id) || host.entity(id).is_none() {
            continue;
        }
        let uuid = host.entity(id).and_then(|e| e.uuid(host)).unwrap_or(0);
        if let Ok(mut st) = STATE.lock() {
            stir(&mut st, uuid);
        }
        ensure_variant(host, id);
        // seduto? (un furetto seduto resta seduto anche dopo aver ricaricato il mondo)
        let sitting = host.entity(id).and_then(|e| e.nbt(host)).is_some_and(|n| matches!(n.get(&"Sitting".into()), Some(Tag::Byte(b)) if *b != 0));
        let (a, b) = {
            let Ok(mut st) = STATE.lock() else { return };
            (rand(&mut st, IDLE2_EVERY.0, IDLE2_EVERY.1), rand(&mut st, SOUND_EVERY.0, SOUND_EVERY.1))
        };
        ferrets.push(Ferret { id, next_idle2: now + a, next_sound: now + b, feed_at: 0, eat: None, garg: None, sitting, idle2_after_eat: false });
    }
    ferrets.retain(|f| host.entity(f.id).is_some());
    for f in ferrets.iter_mut() {
        tick_one(host, f, now);
    }
    if let Ok(mut st) = STATE.lock() {
        // furetti arrivati mentre lavoravo (non succede, ma non li perdo)
        let extra = std::mem::take(&mut st.ferrets);
        ferrets.extend(extra);
        st.ferrets = ferrets;
    }
}

fn tick_one(host: &mut dyn ServerHost, f: &mut Ferret, now: u64) {
    let Some(entity) = host.entity(f.id) else { return };
    // Cervello: all'inizio e quando cambia il nome (Gargamella), controllato ogni secondo.
    if f.garg.is_none() || (now + f.id as u64).is_multiple_of(20) {
        let garg = entity.name(host).as_deref() == Some(GARGAMELLA);
        if f.garg != Some(garg) {
            brain(host, f.id, garg);
            f.garg = Some(garg);
        }
    }
    if f.garg == Some(true) && (now + f.id as u64).is_multiple_of(10) {
        hunt_everyone(host, entity);
    }
    // Mangia.
    if let Some(eat) = f.eat {
        let t = now.saturating_sub(eat.start);
        if let Some(mob) = host.mob(entity) {
            mob.stop(host);
            if let Some(eye) = host.player(eat.player).and_then(|p| p.entity().eye_position(host)) {
                mob.look_at(host, eye);
            }
        }
        if EAT_SOUNDS.contains(&t) {
            let pitch = 0.9 + (t % 7) as f32 * 0.07;
            entity.play_sound(host, "minecraft:entity.generic.eat", 0.5, pitch);
        }
        if t >= EAT_TICKS && !eat.fed {
            if let Some(e) = f.eat.as_mut() {
                e.fed = true;
            }
            finish_eating(host, f, &eat, now);
        }
        if t >= EAT_HOLD {
            f.eat = None;
            // appena addomesticato: la idle2 parte ADESSO, a pasto finito (prima la interrompeva a meta')
            if std::mem::take(&mut f.idle2_after_eat) && !f.sitting {
                broadcast(host, f.id, IDLE2, "", f.sitting);
                let Ok(mut st) = STATE.lock() else { return };
                f.next_idle2 = now + rand(&mut st, IDLE2_EVERY.0, IDLE2_EVERY.1);
            }
        }
        return;
    }
    // Versi, meno spesso di un cane.
    if now >= f.next_sound {
        let pitch = 0.9 + (now % 5) as f32 * 0.05;
        entity.play_sound(host, "dfh_animals:entity.ferret.ambient", 0.7, pitch);
        let Ok(mut st) = STATE.lock() else { return };
        f.next_sound = now + rand(&mut st, SOUND_EVERY.0, SOUND_EVERY.1);
    }
    // Idle2 ogni 70-100 s, solo da fermo (se no riprova tra 5 s).
    // (da seduto niente idle2: si alzerebbe)
    if now >= f.next_idle2 {
        let still = !f.sitting && entity.velocity(host).is_none_or(|v| v[0] * v[0] + v[2] * v[2] < 0.0004);
        if still {
            broadcast(host, f.id, IDLE2, "", false);
            let Ok(mut st) = STATE.lock() else { return };
            f.next_idle2 = now + rand(&mut st, IDLE2_EVERY.0, IDLE2_EVERY.1);
        } else {
            f.next_idle2 = now + 100;
        }
    }
}

/// `entity_interact_specific`: clic destro su un furetto con del cibo in mano.
pub fn interact(host: &mut dyn ServerHost, event: &EntityInteractSpecificEvent<'_>) -> Flow {
    if event.kind != FERRET {
        return Flow::Continue;
    }
    let Ok(id) = u32::try_from(event.entity) else { return Flow::Continue };
    let Some(player) = host.players().acting_player() else { return Flow::Continue };
    let item = event.stack.map(|s| s.item().id(host)).unwrap_or_default();
    let meat = MEAT.contains(&item.as_str());
    if !meat && !OTHER_FOOD.contains(&item.as_str()) {
        // targhetta (Gargamella!) e guinzaglio: come il gatto
        if item == "minecraft:name_tag" || item == "minecraft:lead" {
            return Flow::Continue;
        }
        return toggle_sit(host, id, player);
    }
    let now = {
        let Ok(mut st) = STATE.lock() else { return Flow::Continue };
        let now = st.tick;
        // l'hook scatta per tutte e due le mani: la seconda volta blocco e basta
        if st.last_click == (id, now) {
            return Flow::Cancel;
        }
        st.last_click = (id, now);
        // gia' mangia, o addomesticato e nutrito da meno di 2 minuti (carne): niente, in silenzio
        let Some(f) = st.ferrets.iter().find(|f| f.id == id) else { return Flow::Continue };
        if f.eat.is_some() {
            return Flow::Cancel;
        }
        let ready = f.feed_at;
        drop(st);
        let tamed = host.entity(id).and_then(|e| host.living(e)).and_then(|l| l.is_tamed(host)) == Some(true);
        if meat && tamed && now < ready {
            return Flow::Cancel;
        }
        now
    };
    // un pezzo in meno (non in creativa), dalla mano che lo tiene
    let pe = player.entity();
    if player.is_creative(host) != Some(true)
        && let Some(living) = host.living(pe)
    {
        for hand in [Hand::Main, Hand::Off] {
            if let Some(held) = living.hand_item(host, hand)
                && held.item().id(host) == item
            {
                let _ = living.set_hand_item(host, hand, held.shrink(1));
                break;
            }
        }
    }
    let uuid = pe.uuid(host).unwrap_or(0);
    if let Ok(mut st) = STATE.lock()
        && let Some(f) = st.ferrets.iter_mut().find(|f| f.id == id)
    {
        f.eat = Some(Eat { start: now, fed: false, meat, player: uuid });
    }
    let sitting = STATE.lock().is_ok_and(|st| st.ferrets.iter().any(|f| f.id == id && f.sitting));
    broadcast(host, id, EAT, &item, sitting);
    Flow::Cancel
}

/// Clic destro del padrone senza cibo: si siede o si alza (come cani e gatti). Da seduto non segue e
/// non si teletrasporta: lo fa il goal "siediti" del gatto quando il gioco ha `Sitting` acceso.
fn toggle_sit(host: &mut dyn ServerHost, id: u32, player: PlayerRef) -> Flow {
    let Some(e) = host.entity(id) else { return Flow::Continue };
    if host.living(e).and_then(|l| l.owner(host)) != Some(player.uuid()) {
        return Flow::Continue; // non e' suo (o e' selvatico): niente
    }
    let Some(me) = e.uuid(host) else { return Flow::Continue };
    let sitting = {
        let Ok(mut st) = STATE.lock() else { return Flow::Continue };
        let now = st.tick;
        if st.last_click == (id, now) {
            return Flow::Cancel; // l'altra mano dello stesso clic
        }
        st.last_click = (id, now);
        let Some(f) = st.ferrets.iter_mut().find(|f| f.id == id) else { return Flow::Continue };
        if f.eat.is_some() {
            return Flow::Cancel;
        }
        f.sitting = !f.sitting;
        f.sitting
    };
    run(host, &format!("data merge entity {} {{Sitting:{}b}}", uuid_text(me), u8::from(sitting)));
    if let Some(mob) = host.mob(e) {
        mob.stop(host);
    }
    broadcast(host, id, SIT, "", sitting);
    Flow::Cancel
}

/// Seduto? (per chi chiede lo stato di un furetto)
pub fn sitting(id: u32) -> bool {
    STATE.lock().is_ok_and(|st| st.ferrets.iter().any(|f| f.id == id && f.sitting))
}

// ------------------------------------------------------------------ cibo

fn finish_eating(host: &mut dyn ServerHost, f: &mut Ferret, eat: &Eat, now: u64) {
    let Some(entity) = host.entity(f.id) else { return };
    let Some(pos) = entity.position(host) else { return };
    let Some(me) = entity.uuid(host) else { return };
    let at = format!("{:.2} {:.2} {:.2}", pos[0], pos[1] + 0.6, pos[2]);
    if !eat.meat {
        // non e' carne: arrabbiato (particelle del villager) e Veleno I per 5 s, con le particelle
        run(host, &format!("particle minecraft:angry_villager {at} 0.35 0.25 0.35 0 5"));
        run(host, &format!("effect give {} minecraft:poison 5 0", uuid_text(me)));
        return;
    }
    // carne: lo cura COMPLETAMENTE (selvatico o no)
    if let Some(living) = host.living(entity)
        && let Some(max) = living.max_health(host)
    {
        living.set_health(host, max);
    }
    let tamed = host.living(entity).and_then(|l| l.is_tamed(host)) == Some(true);
    if !tamed {
        let lucky = STATE.lock().map(|mut st| rand(&mut st, 0, 2) == 0).unwrap_or(false);
        if lucky && tame(host, entity, me, eat.player) {
            run(host, &format!("particle minecraft:heart {at} 0.35 0.25 0.35 0 7"));
            f.idle2_after_eat = true; // la idle2 quando finisce di mangiare (vedi `tick_one`)
            f.feed_at = now + FEED_COOLDOWN;
        } else {
            run(host, &format!("particle minecraft:smoke {at} 0.35 0.25 0.35 0.02 7"));
        }
        return;
    }
    // addomesticato: cuori, saturazione piena a chi l'ha nutrito, 20% Rigenerazione I per 3 minuti
    run(host, &format!("particle minecraft:heart {at} 0.35 0.25 0.35 0 5"));
    if let Some(player) = host.player(eat.player) {
        // la saturazione non puo' superare la fame: prima la fame piena, poi la saturazione al massimo
        player.set_food_level(host, 20);
        player.set_saturation(host, 20.0);
        if STATE.lock().map(|mut st| rand(&mut st, 0, 99) < 20).unwrap_or(false) {
            // `true` alla fine = nasconde le particelle
            run(host, &format!("effect give {} minecraft:regeneration 180 0 true", uuid_text(eat.player)));
        }
    }
    f.feed_at = now + FEED_COOLDOWN;
}

/// Addomestica: il padrone si scrive come lo salva il gioco (`Owner`, UUID in 4 interi).
fn tame(host: &mut dyn ServerHost, entity: EntityRef, me: u128, owner: u128) -> bool {
    let p = [(owner >> 96) as u32 as i32, (owner >> 64) as u32 as i32, (owner >> 32) as u32 as i32, owner as u32 as i32];
    run(host, &format!("data merge entity {} {{Owner:[I;{},{},{},{}]}}", uuid_text(me), p[0], p[1], p[2], p[3]));
    host.living(entity).and_then(|l| l.is_tamed(host)) == Some(true)
}

// ------------------------------------------------------------------ cervello

fn brain(host: &mut dyn ServerHost, id: u32, garg: bool) {
    let Some(mob) = host.entity(id).and_then(|e| host.mob(e)) else { return };
    // Del gatto teniamo solo "siediti" e "segui il padrone" (servono da addomesticato).
    let keep = |g: &str| {
        let g = g.to_ascii_lowercase().replace('_', "");
        g.contains("followowner") || g.contains("sitwhenordered")
    };
    for g in mob.goals(host).unwrap_or_default() {
        if !keep(g.id) {
            mob.remove_goal(host, g.id);
        }
    }
    for g in mob.target_goals(host).unwrap_or_default() {
        mob.remove_target_goal(host, g.id);
    }
    let meat: Vec<String> = MEAT.iter().map(|s| s.to_string()).collect();
    let mut goals = vec![
        (0, GoalSpec::Float),
        (3, GoalSpec::LeapAtTarget { yd: 0.3 }),
        (4, GoalSpec::MeleeAttack { speed: 1.2, follow_unseen: true }),
        (7, GoalSpec::Stroll { speed: 0.7, interval: 60, water_avoiding: Some(1.0), swim: false, flying: false }),
        (8, GoalSpec::LookAtPlayer { range: 6.0, probability: 0.02, only_horizontal: false, mobs: false, only: None }),
        (9, GoalSpec::RandomLookAround),
    ];
    if garg {
        // Gargamella non scappa: si gira e morde. Il bersaglio lo sceglie `hunt_everyone`.
        mob.add_target_goal(host, 1, &GoalSpec::HurtByTarget { alert: false });
    } else {
        goals.push((1, GoalSpec::Panic { speed: 1.3, water_range: None }));
        goals.push((5, GoalSpec::Tempt { speed: 0.85, items: meat, can_scare: false }));
        // a caccia solo di conigli
        let prey = MobFilter::Species(vec!["minecraft:rabbit".into()]);
        mob.add_target_goal(host, 1, &GoalSpec::NearestTarget { prey, must_see: true, must_reach: false, interval: 10 });
    }
    for (priority, goal) in goals {
        mob.add_goal(host, priority, &goal);
    }
    if !garg {
        mob.set_target(host, None);
    }
}

/// Gargamella: se non ha gia' qualcuno da mordere, prende il piu' vicino entro 12 blocchi (non il padrone,
/// non chi e' in creativa o spettatore).
fn hunt_everyone(host: &mut dyn ServerHost, me: EntityRef) {
    let Some(mob) = host.mob(me) else { return };
    if mob.target(host).is_some_and(|t| t.alive(host) == Some(true)) {
        return;
    }
    let (Some(pos), Some(level)) = (me.position(host), me.level(host)) else { return };
    let owner = host.living(me).and_then(|l| l.owner(host));
    let r = 12.0;
    let Some(near) = level.entities_in(host, [pos[0] - r, pos[1] - 4.0, pos[2] - r], [pos[0] + r, pos[1] + 4.0, pos[2] + r]) else { return };
    let mut best: Option<(f64, LivingRef)> = None;
    for e in near {
        if e.id() == me.id() {
            continue;
        }
        let Some(living) = host.living(e) else { continue };
        if living.alive(host) != Some(true) {
            continue;
        }
        let uuid = e.uuid(host);
        if uuid.is_some() && uuid == owner {
            continue;
        }
        if let Some(p) = uuid.and_then(|u| host.player(u))
            && (p.is_creative(host) == Some(true) || p.is_spectator(host) == Some(true))
        {
            continue;
        }
        let Some(q) = e.position(host) else { continue };
        let d = (q[0] - pos[0]).powi(2) + (q[1] - pos[1]).powi(2) + (q[2] - pos[2]).powi(2);
        if best.as_ref().is_none_or(|(bd, _)| d < *bd) {
            best = Some((d, living));
        }
    }
    if let Some((_, target)) = best {
        mob.set_target(host, Some(target));
    }
}

// ------------------------------------------------------------------ mantello e messaggi

/// Il mantello del furetto `id` (dal suo tag), None se non e' un furetto o non ce l'ha ancora.
pub fn variant_of(host: &mut dyn ServerHost, id: u32) -> Option<u8> {
    let tags = host.entity(id)?.tags(host)?;
    tags.iter().find_map(|t| t.strip_prefix(VARIANT_TAG)?.parse::<u8>().ok()).filter(|v| (*v as usize) < VARIANTS.len())
}

/// Al primo ingresso nel mondo: mantello a caso (pesato), salvato col furetto.
fn ensure_variant(host: &mut dyn ServerHost, id: u32) {
    if variant_of(host, id).is_some() {
        return;
    }
    let Some(entity) = host.entity(id) else { return };
    let total: u32 = VARIANTS.iter().map(|v| v.1).sum();
    let mut pick = STATE.lock().map(|mut st| rand(&mut st, 0, total as u64 - 1) as u32).unwrap_or(0);
    let mut chosen = 0;
    for (i, (_, w)) in VARIANTS.iter().enumerate() {
        if pick < *w {
            chosen = i;
            break;
        }
        pick -= w;
    }
    entity.add_tag(host, &format!("{VARIANT_TAG}{chosen}"));
}

/// Avvisa i giocatori vicini (64 blocchi, stesso mondo) di un evento del furetto.
fn broadcast(host: &mut dyn ServerHost, id: u32, event: u8, item: &str, sitting: bool) {
    let Some(variant) = variant_of(host, id) else { return };
    let Some(entity) = host.entity(id) else { return };
    let (Some(pos), level) = (entity.position(host), entity.level(host)) else { return };
    let info = FerretInfo { id: id as i32, variant, event, item: item.to_string(), sit: u8::from(sitting) };
    for p in host.players().server_players() {
        let pe = p.entity();
        if pe.level(host) != level {
            continue;
        }
        let Some(q) = pe.position(host) else { continue };
        if (q[0] - pos[0]).powi(2) + (q[2] - pos[2]).powi(2) < 64.0 * 64.0 {
            net::send(host, p, &info);
        }
    }
}

fn run(host: &mut dyn ServerHost, line: &str) {
    let _ = host.commands().run_command(line);
}

/// UUID nella forma dei comandi: `xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx`.
fn uuid_text(u: u128) -> String {
    let h = format!("{u:032x}");
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uuid_is_formatted_like_commands() {
        assert_eq!(uuid_text(0x0123_4567_89ab_cdef_0011_2233_4455_6677), "01234567-89ab-cdef-0011-223344556677");
    }

    #[test]
    fn foods_do_not_overlap() {
        assert!(MEAT.iter().all(|m| !OTHER_FOOD.contains(m)));
    }
}
