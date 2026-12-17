//! DFH - Animals (DFH Productions): gli animali DFH, fatti in Roblox Studio e convertiti per Horizon.
//! Il furetto e' fatto, riggato e animato in Roblox Studio (Eclipse Animator), esportato con il DFH Mob
//! Exporter e convertito da `_tools/dfh-mobtool` in `src/mobs/ferret.rs`.
//! Il tipo copia il gatto (`template: minecraft:cat`, `data/dfh_animals/horizon/entity_type/ferret.json`),
//! ma `ferret.rs` gli cambia il cervello e `carry.rs` lo fa prendere in braccio.
//!
//! Concetto Rust: `Arc` ("contatore di riferimenti atomico") permette a piu' parti del gioco di tenere lo
//! stesso renderer: il gioco ne tiene una copia del puntatore, non dell'oggetto.
use mod_api::*;
use std::sync::Arc;

mod carry;
mod ferret;
mod live;
mod mobanim;
mod mobs;
mod net;

/// Le texture dei mantelli del furetto, nello stesso ordine di `ferret::VARIANTS`.
pub(crate) const FERRET_TEXTURES: [&str; 6] = [
    "dfh_animals:entity/ferret_white",
    "dfh_animals:entity/ferret_sable",
    "dfh_animals:entity/ferret_cinnamon",
    "dfh_animals:entity/ferret_panda",
    "dfh_animals:entity/ferret_albino",
    "dfh_animals:entity/ferret_chocolate",
];

#[derive(Default)]
struct Mod;

#[mod_api::horizon_mod]
impl Hooks for Mod {
    /// I pacchetti del furetto (mantello ed eventi da animare) e la posa "furetto in braccio".
    fn register(&self, registrar: &mut dyn Registrar, _cx: &RegistrationContext) {
        net::register(registrar);
        carry::register(registrar);
    }

    /// Server: furetto entra nel mondo -> in coda per il cervello nuovo (e i creeper per evitarli).
    fn entity_join_level(&self, _host: &mut dyn ServerHost, event: &mut EntityJoinLevelEvent<'_>) -> Flow {
        ferret::joined(event.entity, event.kind);
        Flow::Continue
    }

    fn entity_leave_level(&self, _host: &mut dyn ServerHost, event: &mut EntityLeaveLevelEvent<'_>) {
        if event.kind == ferret::FERRET {
            ferret::left(event.entity);
        }
    }

    /// Server: clic destro su un furetto. Shift a mani vuote = in braccio; poi cibo o "siediti".
    fn entity_interact_specific(&self, host: &mut dyn ServerHost, event: &mut EntityInteractSpecificEvent<'_>) -> Flow {
        if carry::interact(host, event) {
            return Flow::Cancel;
        }
        ferret::interact(host, event)
    }

    /// Chi tiene un furetto lo mette giu' sul blocco cliccato (sul client: niente uso del blocco).
    fn right_click_block(&self, host: HostSide<'_>, event: &mut RightClickBlockEvent<'_>) -> Flow {
        let taken = match host {
            HostSide::Server(host) => carry::right_click_block(host, event.click),
            HostSide::Client(host) => carry::local_carrying(&*host),
        };
        if !taken {
            return Flow::Continue;
        }
        *event.cancellation_result = InteractionResult::Success;
        event.cancelled = true;
        Flow::Cancel
    }

    fn player_logged_in(&self, host: &mut dyn ServerHost, event: &mut PlayerLoggedInEvent<'_>) {
        carry::logged_in(host, event.player);
    }

    fn living_death(&self, host: &mut dyn ServerHost, event: &mut LivingDeathEvent<'_>) -> Flow {
        if event.kind == "minecraft:player"
            && let Some(uuid) = host.entity(event.entity).and_then(|e| e.uuid(host))
        {
            carry::died(host, uuid);
        }
        Flow::Continue
    }

    /// Server, a fine tick: cervelli nuovi, pasti, versi, idle2; furetti presi e messi giu'.
    fn server_tick(&self, host: &mut dyn ServerHost, event: &mut ServerTickEvent<'_>) {
        if matches!(event.phase, ServerTickPhase::ServerTickEnd { .. }) {
            ferret::tick(host);
            carry::tick(host);
        }
    }

    /// Client: chiede al server il mantello dei furetti nuovi.
    fn client_tick_post(&self, host: &mut dyn ClientHost, _event: &mut ClientTickPostEvent) {
        net::client_tick(host);
    }

    fn client_player_logging_out(&self, _host: &mut dyn ClientHost, _event: &mut ClientPlayerLoggingOutEvent) {
        live::reset();
    }

    /// Col furetto in braccio la rotellina non cambia oggetto (lo farebbe saltare giu').
    fn mouse_scrolling(&self, host: &mut dyn ClientHost, _event: &mut MouseScrollingEvent) -> Flow {
        if carry::local_carrying(&*host) { Flow::Cancel } else { Flow::Continue }
    }

    fn get_arm_pose(&self, host: &dyn ClientHost, event: &mut GetArmPoseEvent<'_>) -> Option<ArmPose> {
        carry::arm_pose(host, event)
    }

    fn arm_pose_transform(&self, _host: &dyn ClientHost, event: &mut ArmPoseTransformEvent<'_>) {
        carry::arm_angles(event);
    }

    fn render_player_post(&self, host: &dyn ClientHost, event: &mut RenderPlayerPostEvent<'_>) {
        carry::draw_third_person(host, event);
    }

    fn render_hand(&self, host: &dyn ClientHost, event: &mut RenderHandEvent<'_, '_>) -> Flow {
        carry::draw_first_person(host, event)
    }

    /// Registra il disegno del furetto (al posto di quello del gatto da cui copia il comportamento).
    fn register_entity_renderers(&self, _context: &RegistrationContext, event: &mut RegisterEntityRenderersEvent<'_>) {
        event.renderers.register(
            "dfh_animals:ferret".into(),
            Arc::new(mobanim::MobRenderer { model: &mobs::ferret::MODEL, variants: &FERRET_TEXTURES }),
        );
    }

    /// L'uovo nella scheda "Uova generatrici" della creativa, in fondo.
    fn build_creative_mode_tab_contents(&self, host: &mut dyn ClientHost, event: &mut BuildCreativeModeTabContentsEvent<'_>) {
        if event.tab != "minecraft:spawn_eggs" {
            return;
        }
        if let Some(key) = Identifier::parse("dfh_animals:ferret_spawn_egg").ok().and_then(|id| host.item_key(&id)) {
            event.items.push(ItemStack::of(key));
        }
    }
}
