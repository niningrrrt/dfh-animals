//! Motore dei mob DFH fatti in Roblox Studio: legge i dati che `_tools/dfh-mobtool` genera in
//! `src/mobs/<id>.rs` e disegna il mob osso per osso, animato. Lo stesso file va bene per ogni mob:
//! un mob nuovo = un file generato + una riga in `register_entity_renderers`.
//!
//! Concetto Rust: `&'static [T]` e' una "fetta" di dati che vive per tutto il programma (qui sono
//! costanti scritte nel file generato): il renderer le legge senza copiarle ne' allocare niente.
use mod_api::{BlockEntityDrawContext, CubeFace, EntityRenderState, EntityRenderer};

// ------------------------------------------------------------ dati (generati) --

/// Un mob intero: ossa in ordine (il padre prima dei figli, la radice e' la 0) e animazioni per ruolo.
pub struct MobModel {
    pub id: &'static str,
    /// Ingombro a riposo in pixel: min e max (piedi a y = 0, muso verso -Z).
    pub bounds: [[f32; 3]; 2],
    /// L'osso che segue lo sguardo (gira la testa verso chi guarda).
    pub head: Option<usize>,
    /// Lo sprite della texture (`<mod>:entity/<id>`), None = cubi colorati col colore delle Part.
    pub texture: Option<&'static str>,
    pub bones: &'static [Bone],
    /// Punti dove il mob tiene un oggetto ("paw", "mouth"), nella posa di riposo.
    pub anchors: &'static [Anchor],
    pub walk: Option<&'static Anim>,
    /// Corsa: al posto della camminata quando va veloce (scappa, insegue).
    pub run: Option<&'static Anim>,
    pub idle: Option<&'static Anim>,
    /// Seconda idle, quando la manda il server (ogni tanto, appena addomesticato).
    pub idle2: Option<&'static Anim>,
    /// Mangia (quando gli si da' da mangiare).
    pub eat: Option<&'static Anim>,
    /// Si siede (addomesticato, clic destro del padrone): si gioca una volta e resta all'ultima posa.
    pub sit: Option<&'static Anim>,
    /// In braccio a un giocatore (Shift + clic destro).
    pub carry: Option<&'static Anim>,
    pub attack: Option<&'static Anim>,
    pub death: Option<&'static Anim>,
    pub hurt: Option<&'static Anim>,
}

/// Un punto di aggancio di un oggetto: l'osso che lo porta e dove (pixel, posa di riposo).
pub struct Anchor {
    pub name: &'static str,
    pub bone: usize,
    pub at: [f32; 3],
}

#[allow(dead_code)] // nome e padre servono a chi legge (e ai log), non al disegno
pub struct Bone {
    pub name: &'static str,
    pub parent: Option<usize>,
    pub children: &'static [usize],
    /// Dove sta la giuntura, in pixel (16 = un blocco).
    pub pivot: [f32; 3],
    pub cubes: &'static [Cube],
}

pub struct Cube {
    /// Il nome della Part di Roblox (`eye_left`...).
    pub part: &'static str,
    pub from: [f32; 3],
    pub to: [f32; 3],
    pub rot: Option<CubeRot>,
    /// Colore della Part di Roblox, 0xRRGGBB.
    pub color: u32,
    /// Dove prende la texture ogni faccia (sotto, sopra, davanti, dietro, sinistra, destra), 0..16.
    pub uv: Option<[[f32; 4]; 6]>,
}

pub struct CubeRot {
    pub axis: [f32; 3],
    pub degrees: f32,
    pub center: [f32; 3],
}

#[allow(dead_code)]
pub struct Anim {
    pub duration: f32,
    pub looped: bool,
    /// Spostamento netto in un giro (pixel), gia' tolto dalle chiavi: lo fa il mob camminando.
    pub root_motion: [f32; 3],
    /// Blocchi percorsi in un giro: > 0 = la fase segue la strada fatta (come le zampe vanilla).
    pub stride: f32,
    pub channels: &'static [Channel],
}

/// Le chiavi di un osso: rotazione (quaternione x, y, z, w attorno al perno), spostamento (pixel) e le
/// pendenze al secondo di quei 7 numeri. Tra due chiavi la posa segue una curva di Hermite: parte e arriva
/// con la velocita' giusta, quindi niente "spigoli" (scatti) quando si passa una chiave.
pub struct Channel {
    pub bone: usize,
    pub times: &'static [f32],
    pub rot: &'static [[f32; 4]],
    pub pos: &'static [[f32; 3]],
    pub slope: &'static [[f32; 7]],
}

// ------------------------------------------------------------------ pose --

/// La posa di un osso in un fotogramma.
#[derive(Clone, Copy)]
struct BonePose {
    rot: [f32; 4],
    pos: [f32; 3],
}

const REST: BonePose = BonePose { rot: [0.0, 0.0, 0.0, 1.0], pos: [0.0; 3] };
/// Le ossa massime di un mob (le pose stanno in un array sullo stack: niente allocazioni a ogni fotogramma).
pub const MAX_BONES: usize = 64;

impl Channel {
    fn sample(&self, t: f32) -> BonePose {
        let n = self.times.len();
        if n == 0 {
            return REST;
        }
        if t <= self.times[0] {
            return BonePose { rot: self.rot[0], pos: self.pos[0] };
        }
        if t >= self.times[n - 1] {
            return BonePose { rot: self.rot[n - 1], pos: self.pos[n - 1] };
        }
        // ricerca binaria: la prima chiave dopo t
        let i = self.times.partition_point(|&k| k <= t).clamp(1, n - 1);
        let (t0, t1) = (self.times[i - 1], self.times[i]);
        let h = t1 - t0;
        if h <= 0.0 {
            return BonePose { rot: self.rot[i], pos: self.pos[i] };
        }
        let u = (t - t0) / h;
        // Curva di Hermite: 4 "pesi" che dipendono da u mescolano i due valori e le due pendenze.
        let (u2, u3) = (u * u, u * u * u);
        let (a, b, c, d) = (2.0 * u3 - 3.0 * u2 + 1.0, u3 - 2.0 * u2 + u, -2.0 * u3 + 3.0 * u2, u3 - u2);
        let (r0, r1, m0, m1) = (self.rot[i - 1], self.rot[i], self.slope[i - 1], self.slope[i]);
        // quaternioni "dalla stessa parte" (q e -q sono la stessa rotazione)
        let s = if r0[0] * r1[0] + r0[1] * r1[1] + r0[2] * r1[2] + r0[3] * r1[3] < 0.0 { -1.0 } else { 1.0 };
        let mut rot = [0.0f32; 4];
        for j in 0..4 {
            rot[j] = a * r0[j] + b * h * m0[j] + c * s * r1[j] + d * h * s * m1[j];
        }
        let l = (rot[0] * rot[0] + rot[1] * rot[1] + rot[2] * rot[2] + rot[3] * rot[3]).sqrt().max(1e-9);
        let (p0, p1) = (self.pos[i - 1], self.pos[i]);
        let pos = std::array::from_fn(|j| a * p0[j] + b * h * m0[4 + j] + c * p1[j] + d * h * m1[4 + j]);
        BonePose { rot: rot.map(|v| v / l), pos }
    }
}

impl Anim {
    /// Mescola questa animazione al tempo `t` (secondi) dentro `poses` con peso `w` (0..1).
    fn apply(&self, t: f32, w: f32, poses: &mut [BonePose]) {
        if w <= 0.0 {
            return;
        }
        let t = if self.looped { t.rem_euclid(self.duration) } else { t.clamp(0.0, self.duration) };
        for c in self.channels {
            let Some(p) = poses.get_mut(c.bone) else { continue };
            let s = c.sample(t);
            if w >= 1.0 {
                *p = s;
            } else {
                p.rot = slerp(p.rot, s.rot, w);
                p.pos = lerp3(p.pos, s.pos, w);
            }
        }
    }
}

// ------------------------------------------------------------- renderer --

/// Il renderer di un mob: uno per tipo di entita', tutte le creature di quel tipo lo usano.
pub struct MobRenderer {
    pub model: &'static MobModel,
    /// Le texture delle varianti (indice = variante che manda il server); vuoto = solo `model.texture`.
    pub variants: &'static [&'static str],
}

/// Lo sprite bianco per i cubi senza texture (colorati col colore della Part).
const WHITE: &str = "horizon/white";

/// Quanto dura "mangia" (secondi): l'oggetto sparisce quando il mob rimette giu' le zampe.
pub const EAT_SECONDS: f32 = 2.7;
/// Fino a quando l'oggetto sta nella zampa, poi va in bocca.
const EAT_PAW_SECONDS: f32 = 1.0;

/// Un oggetto da disegnare attaccato a un osso: (osso, punto in pixel, sprite).
type Held = Option<(usize, [f32; 3], String)>;

impl EntityRenderer for MobRenderer {
    fn submit(&self, entity: &EntityRenderState, draw: &mut dyn BlockEntityDrawContext) -> Result<(), String> {
        let m = self.model;
        if m.bones.len() > MAX_BONES {
            return Err(format!("{}: {} ossa, al massimo {MAX_BONES}", m.id, m.bones.len()));
        }
        let mut poses = [REST; MAX_BONES];
        let mut look = (0.0f32, 0.0f32);
        let mut red = false;
        let mut held: Held = None;
        let mut eyes_closed = false;
        // Variante ed evento in corso (dal server, vedi `live.rs`).
        let live = crate::live::lookup(entity.id, entity.age, draw.game_time());
        let texture = live
            .variant
            .and_then(|v| self.variants.get(v as usize).copied())
            .or(m.texture);

        draw.push();
        match &entity.living {
            Some(l) => {
                // Come `LivingEntityRenderer.setupRotations`: corpo girato, poi caduta di lato da morto.
                draw.rotate_about([0.0, 1.0, 0.0], 180.0 - l.body_rot, [0.0; 3]);
                if l.death_time > 0.0 {
                    let f = ((l.death_time - 1.0) / 20.0 * 1.6).max(0.0).sqrt().min(1.0);
                    draw.rotate_about([0.0, 0.0, 1.0], f * 90.0, [0.0; 3]);
                } else if l.is_upside_down {
                    let h = (m.bounds[1][1] + 1.0) / 16.0;
                    draw.translate([0.0, h, 0.0]);
                    draw.rotate_about([0.0, 0.0, 1.0], 180.0, [0.0; 3]);
                }
                let s = l.scale * l.age_scale;
                if (s - 1.0).abs() > 1e-4 {
                    draw.scale([s; 3]);
                }
                // 1) idle sempre sotto
                if let Some(idle) = m.idle {
                    idle.apply(entity.age / 20.0, 1.0, &mut poses);
                }
                // 2) camminata e corsa: la fase segue la strada fatta (walk_animation_pos ~ 4 x blocchi),
                //    il peso la velocita' (walk_animation_speed ~ 4 x blocchi per tick, al massimo 1).
                let speed = l.walk_animation_speed;
                let mut moving = 0.0;
                if let Some(walk) = m.walk {
                    let natural = if walk.stride > 0.0 { 4.0 * walk.stride / walk.duration / 20.0 } else { 0.1 };
                    moving = smooth((speed / (0.5 * natural)).min(1.0));
                    // la corsa prende il posto della camminata tra 0,40 e 0,70 (da ~2 a ~3,5 blocchi al secondo)
                    let run_w = if m.run.is_some() { smooth(((speed - 0.40) / 0.30).clamp(0.0, 1.0)) } else { 0.0 };
                    walk.apply(phase(walk, l.walk_animation_pos, entity.age), moving * (1.0 - run_w), &mut poses);
                    if let Some(run) = m.run {
                        run.apply(phase(run, l.walk_animation_pos, entity.age), moving * run_w, &mut poses);
                    }
                }
                // 3) seduto: Ferret_SitDown e' gia' seduto dal primo fotogramma (coda e orecchie si muovono):
                //    si gioca in loop, si siede in 0,5 s e si alza in 0,4 s. Seduto = occhi chiusi.
                if let (Some(a), Some((sitting, t))) = (m.sit, live.sit) {
                    let (at, w) = if sitting {
                        (t, smooth((t / 0.5).min(1.0)))
                    } else {
                        (0.0, 1.0 - smooth((t / 0.4).min(1.0)))
                    };
                    a.apply(at, w, &mut poses);
                    eyes_closed = sitting && w > 0.5;
                }
                // 4) eventi del server: idle2 (solo da fermo) e mangia (sopra tutto)
                if let Some((kind, t, item)) = &live.event {
                    match *kind {
                        crate::live::IDLE2 => {
                            if let Some(a) = m.idle2 {
                                let w = envelope(*t, a.duration, 0.25, 0.35) * (1.0 - moving);
                                a.apply(*t, w, &mut poses);
                            }
                        }
                        crate::live::EAT => {
                            // l'animazione dura quanto e' lunga (Ferret_EatingFood: 4,07 s), l'oggetto solo fino a 2,7 s
                            if let Some(a) = m.eat {
                                a.apply(*t, envelope(*t, a.duration, 0.15, 0.25), &mut poses);
                            }
                            if *t < EAT_SECONDS {
                                // nella zampa il primo secondo (solo se l'animazione la alza), poi in bocca
                                let spot = if m.eat.is_some() && *t < EAT_PAW_SECONDS { "paw" } else { "mouth" };
                                if let Some(a) = m.anchors.iter().find(|a| a.name == spot) {
                                    held = Some((a.bone, a.at, item_sprite(item)));
                                }
                            }
                        }
                        _ => {}
                    }
                }
                look = (l.y_rot, l.x_rot);
                red = l.has_red_overlay;
            }
            None => draw.rotate_about([0.0, 1.0, 0.0], 180.0 - entity.yaw, [0.0; 3]),
        }
        self.bone(draw, 0, &poses, &Style { look, red, texture, held: &held, eyes_closed });
        draw.pop();
        Ok(())
    }
}

impl MobRenderer {
    /// Il mob nella posa di `anim` al tempo `t` (secondi), da solo (senza entita'): per il furetto in
    /// braccio a un giocatore (`carry.rs`). I piedi sono all'origine di `draw`, il muso verso -Z.
    pub fn draw_posed(&self, draw: &mut dyn BlockEntityDrawContext, anim: Option<&Anim>, t: f32, variant: Option<u8>) {
        let mut poses = [REST; MAX_BONES];
        if let Some(a) = anim {
            a.apply(t, 1.0, &mut poses);
        }
        let texture = variant.and_then(|v| self.variants.get(v as usize).copied()).or(self.model.texture);
        self.bone(draw, 0, &poses, &Style { look: (0.0, 0.0), red: false, texture, held: &None, eyes_closed: false });
    }
}

/// Come disegnare le ossa in questo fotogramma.
struct Style<'a> {
    /// Dove guarda (gradi: di lato, in su).
    look: (f32, f32),
    /// Appena colpito: tutto piu' rosso.
    red: bool,
    texture: Option<&'a str>,
    held: &'a Held,
    /// Seduto: occhi "chiusi" (lunghi e stretti).
    eyes_closed: bool,
}

/// Un occhio chiuso: largo 1,4 volte e alto 0,28 volte, un filo piu' in basso. Lo spessore (il lato piu'
/// corto in orizzontale) resta uguale.
fn closed_eye(from: [f32; 3], to: [f32; 3]) -> ([f32; 3], [f32; 3]) {
    let c = [0, 1, 2].map(|k| (from[k] + to[k]) / 2.0);
    let mut h = [0, 1, 2].map(|k| (to[k] - from[k]).abs() / 2.0);
    let wide = if h[0] > h[2] { 0 } else { 2 };
    h[wide] *= 1.4;
    h[1] *= 0.28;
    let cy = c[1] - h[1] * 0.5;
    ([c[0] - h[0], cy - h[1], c[2] - h[2]], [c[0] + h[0], cy + h[1], c[2] + h[2]])
}

/// La fase (secondi dentro l'animazione) di una camminata/corsa: segue la strada fatta se ha un passo.
fn phase(a: &Anim, walk_pos: f32, age: f32) -> f32 {
    if a.stride > 0.0 { walk_pos / 4.0 / a.stride * a.duration } else { age / 20.0 }
}

/// Peso di un'animazione che dura `len` secondi: sale in `fade_in`, scende negli ultimi `fade_out`.
fn envelope(t: f32, len: f32, fade_in: f32, fade_out: f32) -> f32 {
    if t < 0.0 || t >= len {
        return 0.0;
    }
    smooth((t / fade_in).min(1.0)) * smooth(((len - t) / fade_out).min(1.0))
}

/// Lo sprite di un oggetto: `minecraft:cooked_beef` -> `item/cooked_beef` (nell'atlante quelli di Minecraft
/// non hanno il prefisso), `mod:x` -> `mod:item/x`.
fn item_sprite(id: &str) -> String {
    match id.split_once(':') {
        Some(("minecraft", path)) => format!("item/{path}"),
        None => format!("item/{id}"),
        Some((ns, path)) => format!("{ns}:item/{path}"),
    }
}

impl MobRenderer {
    fn bone(&self, draw: &mut dyn BlockEntityDrawContext, i: usize, poses: &[BonePose], st: &Style) {
        let (look, red, texture, held) = (st.look, st.red, st.texture, st.held);
        let b = &self.model.bones[i];
        let pivot = b.pivot.map(|v| v / 16.0);
        draw.push();
        // Lo sguardo: la testa gira verso chi guarda (verso opposto a quello di Minecraft: qui l'asse e' "in su").
        if self.model.head == Some(i) {
            draw.rotate_about([0.0, 1.0, 0.0], -look.0.clamp(-60.0, 60.0) * 0.6, pivot);
            draw.rotate_about([1.0, 0.0, 0.0], -look.1.clamp(-45.0, 45.0) * 0.5, pivot);
        }
        let p = poses[i];
        if p.pos != [0.0; 3] {
            draw.translate(p.pos.map(|v| v / 16.0));
        }
        let (axis, deg) = axis_angle(p.rot);
        if deg.abs() > 0.01 {
            draw.rotate_about(axis, deg, pivot);
        }
        for c in b.cubes {
            // Con la texture: ogni faccia prende il suo rettangolo e il colore resta bianco (= quello dipinto).
            // Senza: lo sprite bianco con UV fisse al centro (quelle automatiche uscirebbero dallo sprite)
            // tinto col colore della Part.
            let (faces, base) = match (texture, &c.uv) {
                (Some(t), Some(uv)) => (std::array::from_fn(|i| Some(CubeFace::new(t).with_uv(uv[i]))), 0xFFFFFF),
                _ => ([Some(CubeFace::new(WHITE).with_uv([4.0, 4.0, 12.0, 12.0])); 6], c.color),
            };
            let tint = if red { mix(base, 0xFF0000, 0.45) } else { base };
            let (from, to) = if st.eyes_closed && c.part.starts_with("eye") { closed_eye(c.from, c.to) } else { (c.from, c.to) };
            match &c.rot {
                Some(r) => {
                    draw.push();
                    draw.rotate_about(r.axis, r.degrees, r.center.map(|v| v / 16.0));
                    draw.cube(from, to, faces, tint);
                    draw.pop();
                }
                None => {
                    draw.cube(from, to, faces, tint);
                }
            }
        }
        if let Some((bone, at, sprite)) = held
            && *bone == i
        {
            draw_item(draw, *at, sprite, if red { 0xFF9999 } else { 0xFFFFFF });
        }
        for &child in b.children {
            self.bone(draw, child, poses, st);
        }
        draw.pop();
    }
}

/// L'oggetto tenuto: un quadrato piatto con la sua icona, di taglio rispetto al mob (si vede di lato,
/// come la volpe con l'oggetto in bocca), disegnato dalle due parti. `at` in pixel, il quadrato e' 5 pixel.
fn draw_item(draw: &mut dyn BlockEntityDrawContext, at: [f32; 3], sprite: &str, tint: u32) {
    const S: f32 = 2.6;
    // appena davanti (-Z) e un po' in basso: il centro dell'icona sta tra i denti / sopra la zampa
    let c = [at[0] / 16.0, (at[1] - 0.5) / 16.0, (at[2] - 0.9) / 16.0];
    let s = S / 16.0;
    let (y0, y1, z0, z1) = (c[1] - s, c[1] + s, c[2] - s, c[2] + s);
    let x = c[0];
    // visto da +X (sinistra = +Z) e da -X (sinistra = -Z)
    draw.quad(sprite, [[x, y1, z1], [x, y0, z1], [x, y0, z0], [x, y1, z0]], [0.0, 0.0, 16.0, 16.0], tint);
    draw.quad(sprite, [[x, y1, z0], [x, y0, z0], [x, y0, z1], [x, y1, z1]], [16.0, 0.0, 0.0, 16.0], tint);
}

// -------------------------------------------------------------- matematica --

fn lerp3(a: [f32; 3], b: [f32; 3], u: f32) -> [f32; 3] {
    [a[0] + (b[0] - a[0]) * u, a[1] + (b[1] - a[1]) * u, a[2] + (b[2] - a[2]) * u]
}

fn slerp(a: [f32; 4], b: [f32; 4], u: f32) -> [f32; 4] {
    let mut d = a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3];
    let mut b = b;
    if d < 0.0 {
        b = b.map(|v| -v);
        d = -d;
    }
    let (ka, kb) = if d > 0.9995 {
        (1.0 - u, u)
    } else {
        let th = d.acos();
        let s = th.sin();
        (((1.0 - u) * th).sin() / s, (u * th).sin() / s)
    };
    let q = [a[0] * ka + b[0] * kb, a[1] * ka + b[1] * kb, a[2] * ka + b[2] * kb, a[3] * ka + b[3] * kb];
    let l = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    q.map(|v| v / l)
}

/// Asse e angolo (gradi) di un quaternione, per `rotate_about`.
fn axis_angle(q: [f32; 4]) -> ([f32; 3], f32) {
    let q = if q[3] < 0.0 { q.map(|v| -v) } else { q };
    let s = (1.0 - q[3] * q[3]).max(0.0).sqrt();
    if s < 1e-6 {
        return ([0.0, 1.0, 0.0], 0.0);
    }
    ([q[0] / s, q[1] / s, q[2] / s], 2.0 * q[3].min(1.0).acos().to_degrees())
}

fn smooth(x: f32) -> f32 {
    x * x * (3.0 - 2.0 * x)
}

fn mix(a: u32, b: u32, k: f32) -> u32 {
    let ch = |v: u32, s: u32| ((v >> s) & 0xFF) as f32;
    let one = |s: u32| ((ch(a, s) + (ch(b, s) - ch(a, s)) * k).round() as u32) << s;
    one(16) | one(8) | one(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    static CH: Channel = Channel {
        bone: 0,
        times: &[0.0, 1.0, 2.0],
        rot: &[[0.0, 0.0, 0.0, 1.0], [0.0, 0.70710677, 0.0, 0.70710677], [0.0, 0.0, 0.0, 1.0]],
        pos: &[[0.0; 3], [2.0, 0.0, 0.0], [0.0; 3]],
        slope: &[[0.0; 7]; 3],
    };

    #[test]
    fn channel_interpolates_between_keys() {
        let p = CH.sample(0.5);
        assert!((p.pos[0] - 1.0).abs() < 1e-5);
        let (axis, deg) = axis_angle(p.rot);
        assert!((deg - 45.0).abs() < 1e-3 && (axis[1] - 1.0).abs() < 1e-4);
        assert_eq!(CH.sample(5.0).pos, [0.0; 3]);
    }

    #[test]
    fn colors_mix() {
        assert_eq!(mix(0x000000, 0xFF0000, 1.0), 0xFF0000);
        assert_eq!(mix(0x102030, 0x102030, 0.5), 0x102030);
    }
}
