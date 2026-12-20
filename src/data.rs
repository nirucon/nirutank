//! The game's definitions: terrain, vehicles, ammunition, board sizes,
//! theatres and the campaign. They are TOML files in `data/`, built into
//! the program, so new vehicles, terrain, maps and missions need no code.
//! [`Data::get`] parses and checks them once; every other module refers to
//! definitions by their index in these lists.
//!
//! The SHA-256 of the files is the rules fingerprint: two players can only
//! play a network game when theirs are the same.
use crate::hash::{hex, sha256};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::OnceLock;

const TERRAIN: &str = include_str!("../data/terrain.toml");
const VEHICLES: &str = include_str!("../data/vehicles.toml");
const AMMO: &str = include_str!("../data/ammo.toml");
const RULES: &str = include_str!("../data/rules.toml");
const THEATRES: &str = include_str!("../data/theatres.toml");
const CAMPAIGN: &str = include_str!("../data/campaign.toml");

/// Who may stand on a terrain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Allow {
    All,
    None,
    Tag(String),
}

#[derive(Clone, Debug)]
pub struct Terrain {
    pub id: String,
    pub name: String,
    pub look: String,
    pub armour: u8,
    pub hides: bool,
    pub cover: bool,
    pub vehicles: Allow,
    pub description: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ability {
    None,
    /// Shoots down drones whose area comes within `range` cells.
    AntiAir {
        range: u8,
    },
    /// `shots` shells in one turn, then `cooldown` own turns to reload.
    Barrage {
        shots: u8,
        cooldown: u8,
    },
}

/// A cell offset (column, row).
pub type Cell = (i32, i32);

#[derive(Clone, Debug)]
pub struct Vehicle {
    pub id: String,
    pub name: String,
    /// The four orientations (0, 90, 180, 270 degrees clockwise), each a
    /// list of cells with the top-left of its bounding box at (0, 0).
    pub orients: [Vec<Cell>; 4],
    /// Orientations with distinct cell sets (for the computer's counting).
    pub distinct: Vec<usize>,
    /// Width and height of orientation 0.
    pub w: i32,
    pub h: i32,
    pub sprite: String,
    pub armour: u8,
    pub tags: Vec<String>,
    pub ability: Ability,
    pub unlock: bool,
    pub description: String,
}

impl Vehicle {
    pub fn len(&self) -> usize {
        self.orients[0].len()
    }

    pub fn is_empty(&self) -> bool {
        self.orients[0].is_empty()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    Damage,
    Reveal,
    Smoke,
}

#[derive(Clone, Debug)]
pub struct Ammo {
    pub id: String,
    pub name: String,
    pub key: char,
    /// Offsets from the aimed cell.
    pub pattern: Vec<Cell>,
    pub effect: Effect,
    /// Smoke: how many enemy turns it lasts.
    pub turns: u8,
    pub description: String,
}

#[derive(Clone, Debug)]
pub struct Size {
    pub n: usize,
    pub name: String,
    pub minutes: u32,
    /// Vehicle indices.
    pub roster: Vec<usize>,
    /// Per ammo index: how many; `None` = unlimited.
    pub ammo: Vec<Option<u8>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FeatureKind {
    Blobs,
    Lakes,
    River,
    Fjord,
    Blocks,
    Scatter,
}

#[derive(Clone, Debug)]
pub struct Feature {
    pub terrain: usize,
    pub kind: FeatureKind,
    pub amount: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weather {
    None,
    Snowstorm,
}

#[derive(Clone, Debug)]
pub struct Theatre {
    pub id: String,
    pub name: String,
    pub ground: usize,
    pub weather: Weather,
    pub features: Vec<Feature>,
    pub unlock: String,
    pub description: String,
}

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum Level {
    Easy,
    Normal,
    Hard,
}

impl Level {
    pub const ALL: [Level; 3] = [Level::Easy, Level::Normal, Level::Hard];

    pub fn id(self) -> &'static str {
        match self {
            Level::Easy => "easy",
            Level::Normal => "normal",
            Level::Hard => "hard",
        }
    }

    pub fn parse(s: &str) -> Option<Level> {
        Level::ALL.into_iter().find(|l| l.id() == s)
    }

    pub fn label(self) -> &'static str {
        match self {
            Level::Easy => "EASY",
            Level::Normal => "NORMAL",
            Level::Hard => "HARD",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Mission {
    pub id: String,
    pub theatre: usize,
    pub title: String,
    pub size: usize,
    pub level: Level,
    pub extras: Vec<usize>,
    pub unlocks: Vec<String>,
    pub briefing: Vec<String>,
}

pub struct Data {
    pub terrain: Vec<Terrain>,
    pub vehicles: Vec<Vehicle>,
    pub ammo: Vec<Ammo>,
    pub sizes: Vec<Size>,
    pub theatres: Vec<Theatre>,
    pub missions: Vec<Mission>,
    /// SHA-256 of the definition files, as 16 hex digits.
    pub fingerprint: String,
}

// ── Raw TOML ────────────────────────────────────────────────────────────

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawTerrain {
    id: String,
    name: String,
    look: String,
    #[serde(default = "one")]
    armour: u8,
    #[serde(default)]
    hides: bool,
    #[serde(default)]
    cover: bool,
    #[serde(default = "all")]
    vehicles: String,
    #[serde(default)]
    description: String,
}

fn one() -> u8 {
    1
}

fn all() -> String {
    "all".into()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawAbility {
    kind: String,
    #[serde(default)]
    range: u8,
    #[serde(default)]
    shots: u8,
    #[serde(default)]
    cooldown: u8,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawVehicle {
    id: String,
    name: String,
    cells: Vec<String>,
    #[serde(default)]
    sprite: String,
    #[serde(default = "one")]
    armour: u8,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    ability: Option<RawAbility>,
    #[serde(default)]
    unlock: bool,
    #[serde(default)]
    description: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawAmmo {
    id: String,
    name: String,
    key: String,
    pattern: Vec<String>,
    effect: String,
    #[serde(default)]
    turns: u8,
    #[serde(default)]
    description: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSize {
    n: usize,
    name: String,
    minutes: u32,
    roster: Vec<String>,
    #[serde(default)]
    ammo: BTreeMap<String, u8>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFeature {
    terrain: String,
    kind: String,
    amount: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawTheatre {
    id: String,
    name: String,
    ground: String,
    #[serde(default)]
    weather: String,
    #[serde(default)]
    unlock: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    features: Vec<RawFeature>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawMission {
    id: String,
    theatre: String,
    title: String,
    size: usize,
    level: String,
    #[serde(default)]
    extras: Vec<String>,
    #[serde(default)]
    unlocks: Vec<String>,
    #[serde(default)]
    briefing: Vec<String>,
}

#[derive(Deserialize)]
struct TerrainFile {
    terrain: Vec<RawTerrain>,
}
#[derive(Deserialize)]
struct VehicleFile {
    vehicle: Vec<RawVehicle>,
}
#[derive(Deserialize)]
struct AmmoFile {
    ammo: Vec<RawAmmo>,
}
#[derive(Deserialize)]
struct RulesFile {
    size: Vec<RawSize>,
}
#[derive(Deserialize)]
struct TheatreFile {
    theatre: Vec<RawTheatre>,
}
#[derive(Deserialize)]
struct CampaignFile {
    mission: Vec<RawMission>,
}

/// Parse a shape ("#" rows) into cells.
pub fn parse_shape(rows: &[String]) -> Result<Vec<Cell>, String> {
    let mut cells = Vec::new();
    for (y, row) in rows.iter().enumerate() {
        for (x, ch) in row.chars().enumerate() {
            match ch {
                '#' => cells.push((x as i32, y as i32)),
                '.' | ' ' => {}
                other => return Err(format!("unexpected {other:?} in a shape")),
            }
        }
    }
    if cells.is_empty() {
        return Err("an empty shape".into());
    }
    Ok(cells)
}

/// Rotate cells 90 degrees clockwise and move them back to (0, 0).
pub fn rotate(cells: &[Cell]) -> Vec<Cell> {
    let h = cells.iter().map(|c| c.1).max().unwrap_or(0);
    normalize(cells.iter().map(|&(x, y)| (h - y, x)).collect())
}

fn normalize(mut cells: Vec<Cell>) -> Vec<Cell> {
    let mx = cells.iter().map(|c| c.0).min().unwrap_or(0);
    let my = cells.iter().map(|c| c.1).min().unwrap_or(0);
    for c in cells.iter_mut() {
        c.0 -= mx;
        c.1 -= my;
    }
    cells.sort_by_key(|c| (c.1, c.0));
    cells
}

/// A pattern centred on its middle cell.
fn centred(rows: &[String]) -> Result<Vec<Cell>, String> {
    let cells = parse_shape(rows)?;
    let h = rows.len() as i32;
    let w = rows.iter().map(|r| r.chars().count()).max().unwrap_or(0) as i32;
    if h % 2 == 0 || w % 2 == 0 {
        return Err("a pattern needs an odd width and height".into());
    }
    Ok(cells
        .into_iter()
        .map(|(x, y)| (x - w / 2, y - h / 2))
        .collect())
}

fn valid_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 24
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

impl Data {
    /// The built-in definitions, parsed once.
    pub fn get() -> &'static Data {
        static DATA: OnceLock<Data> = OnceLock::new();
        DATA.get_or_init(|| {
            Data::parse(TERRAIN, VEHICLES, AMMO, RULES, THEATRES, CAMPAIGN)
                .unwrap_or_else(|e| panic!("nirutank: the built-in data is broken: {e}"))
        })
    }

    pub fn parse(
        terrain: &str,
        vehicles: &str,
        ammo: &str,
        rules: &str,
        theatres: &str,
        campaign: &str,
    ) -> Result<Data, String> {
        let mut all_text = String::new();
        for t in [terrain, vehicles, ammo, rules, theatres, campaign] {
            all_text.push_str(t);
            all_text.push('\0');
        }
        let fingerprint = hex(&sha256(all_text.as_bytes()))[..16].to_string();

        let tf: TerrainFile = toml::from_str(terrain).map_err(|e| format!("terrain.toml: {e}"))?;
        let mut terr = Vec::new();
        for r in tf.terrain {
            if !valid_id(&r.id) {
                return Err(format!("terrain id {:?}", r.id));
            }
            let vehicles = match r.vehicles.as_str() {
                "all" => Allow::All,
                "none" => Allow::None,
                t => match t.strip_prefix("tag:") {
                    Some(tag) if !tag.is_empty() => Allow::Tag(tag.to_string()),
                    _ => return Err(format!("terrain {}: vehicles {:?}", r.id, r.vehicles)),
                },
            };
            terr.push(Terrain {
                id: r.id,
                name: r.name,
                look: r.look,
                armour: r.armour.clamp(1, 9),
                hides: r.hides,
                cover: r.cover,
                vehicles,
                description: r.description,
            });
        }
        let terrain_idx = |id: &str| -> Result<usize, String> {
            terr.iter()
                .position(|t| t.id == id)
                .ok_or_else(|| format!("unknown terrain {id:?}"))
        };

        let vf: VehicleFile =
            toml::from_str(vehicles).map_err(|e| format!("vehicles.toml: {e}"))?;
        let mut veh = Vec::new();
        for r in vf.vehicle {
            if !valid_id(&r.id) {
                return Err(format!("vehicle id {:?}", r.id));
            }
            let base = normalize(parse_shape(&r.cells).map_err(|e| format!("{}: {e}", r.id))?);
            if base.len() > 9 {
                return Err(format!("vehicle {}: more than nine cells", r.id));
            }
            let r1 = rotate(&base);
            let r2 = rotate(&r1);
            let r3 = rotate(&r2);
            let orients = [base.clone(), r1, r2, r3];
            let mut distinct: Vec<usize> = Vec::new();
            for i in 0..4 {
                if !distinct.iter().any(|&j| orients[j] == orients[i]) {
                    distinct.push(i);
                }
            }
            let w = base.iter().map(|c| c.0).max().unwrap_or(0) + 1;
            let h = base.iter().map(|c| c.1).max().unwrap_or(0) + 1;
            let ability = match &r.ability {
                None => Ability::None,
                Some(a) => match a.kind.as_str() {
                    "antiair" => Ability::AntiAir {
                        range: a.range.min(4),
                    },
                    "barrage" => Ability::Barrage {
                        shots: a.shots.clamp(2, 4),
                        cooldown: a.cooldown.min(20),
                    },
                    k => return Err(format!("vehicle {}: ability {k:?}", r.id)),
                },
            };
            veh.push(Vehicle {
                id: r.id,
                name: r.name,
                orients,
                distinct,
                w,
                h,
                sprite: r.sprite,
                armour: r.armour.clamp(1, 9),
                tags: r.tags,
                ability,
                unlock: r.unlock,
                description: r.description,
            });
        }
        let vehicle_idx = |id: &str| -> Result<usize, String> {
            veh.iter()
                .position(|v| v.id == id)
                .ok_or_else(|| format!("unknown vehicle {id:?}"))
        };

        let af: AmmoFile = toml::from_str(ammo).map_err(|e| format!("ammo.toml: {e}"))?;
        let mut am = Vec::new();
        for r in af.ammo {
            if !valid_id(&r.id) || r.id == "barrage" {
                return Err(format!("ammo id {:?}", r.id));
            }
            let effect = match r.effect.as_str() {
                "damage" => Effect::Damage,
                "reveal" => Effect::Reveal,
                "smoke" => Effect::Smoke,
                e => return Err(format!("ammo {}: effect {e:?}", r.id)),
            };
            let mut kc = r.key.chars();
            let key = match (kc.next(), kc.next()) {
                (Some(c), None) => c,
                _ => return Err(format!("ammo {}: key {:?}", r.id, r.key)),
            };
            am.push(Ammo {
                pattern: centred(&r.pattern).map_err(|e| format!("ammo {}: {e}", r.id))?,
                id: r.id,
                name: r.name,
                key,
                effect,
                turns: r.turns.clamp(1, 9),
                description: r.description,
            });
        }
        if am.first().map(|a| a.effect) != Some(Effect::Damage) {
            return Err("the first ammunition must be a shell".into());
        }

        let rf: RulesFile = toml::from_str(rules).map_err(|e| format!("rules.toml: {e}"))?;
        let mut sizes = Vec::new();
        for r in rf.size {
            if !(6..=16).contains(&r.n) {
                return Err(format!("board size {}", r.n));
            }
            let roster = r
                .roster
                .iter()
                .map(|v| vehicle_idx(v))
                .collect::<Result<Vec<_>, _>>()?;
            let mut counts = vec![None; am.len()];
            for (k, v) in &r.ammo {
                let i = am
                    .iter()
                    .position(|a| &a.id == k)
                    .ok_or_else(|| format!("size {}: unknown ammo {k}", r.n))?;
                if i > 0 {
                    counts[i] = Some(*v);
                }
            }
            for (i, c) in counts.iter_mut().enumerate().skip(1) {
                if c.is_none() && !r.ammo.contains_key(&am[i].id) {
                    *c = Some(0);
                }
            }
            sizes.push(Size {
                n: r.n,
                name: r.name,
                minutes: r.minutes,
                roster,
                ammo: counts,
            });
        }

        let thf: TheatreFile =
            toml::from_str(theatres).map_err(|e| format!("theatres.toml: {e}"))?;
        let mut th = Vec::new();
        for r in thf.theatre {
            if !valid_id(&r.id) {
                return Err(format!("theatre id {:?}", r.id));
            }
            let mut features = Vec::new();
            for f in &r.features {
                let kind = match f.kind.as_str() {
                    "blobs" => FeatureKind::Blobs,
                    "lakes" => FeatureKind::Lakes,
                    "river" => FeatureKind::River,
                    "fjord" => FeatureKind::Fjord,
                    "blocks" => FeatureKind::Blocks,
                    "scatter" => FeatureKind::Scatter,
                    k => return Err(format!("theatre {}: feature kind {k:?}", r.id)),
                };
                features.push(Feature {
                    terrain: terrain_idx(&f.terrain)?,
                    kind,
                    amount: f.amount.min(60),
                });
            }
            let ground = terrain_idx(&r.ground)?;
            if terr[ground].vehicles != Allow::All {
                return Err(format!("theatre {}: ground must hold every vehicle", r.id));
            }
            th.push(Theatre {
                id: r.id,
                name: r.name,
                ground,
                weather: match r.weather.as_str() {
                    "" | "none" => Weather::None,
                    "snowstorm" => Weather::Snowstorm,
                    w => return Err(format!("theatre: weather {w:?}")),
                },
                features,
                unlock: r.unlock,
                description: r.description,
            });
        }
        if th.is_empty() || !th[0].unlock.is_empty() {
            return Err("the first theatre must be open from the start".into());
        }

        let cf: CampaignFile =
            toml::from_str(campaign).map_err(|e| format!("campaign.toml: {e}"))?;
        let mut missions = Vec::new();
        for r in cf.mission {
            let theatre = th
                .iter()
                .position(|t| t.id == r.theatre)
                .ok_or_else(|| format!("mission {}: unknown theatre", r.id))?;
            let size = sizes
                .iter()
                .position(|s| s.n == r.size)
                .ok_or_else(|| format!("mission {}: no board size {}", r.id, r.size))?;
            let extras = r
                .extras
                .iter()
                .map(|v| vehicle_idx(v))
                .collect::<Result<Vec<_>, _>>()?;
            missions.push(Mission {
                id: r.id,
                theatre,
                title: r.title,
                size,
                level: Level::parse(&r.level)
                    .ok_or_else(|| format!("mission level {:?}", r.level))?,
                extras,
                unlocks: r.unlocks,
                briefing: r.briefing,
            });
        }
        Ok(Data {
            terrain: terr,
            vehicles: veh,
            ammo: am,
            sizes,
            theatres: th,
            missions,
            fingerprint,
        })
    }

    pub fn vehicle(&self, id: &str) -> Option<usize> {
        self.vehicles.iter().position(|v| v.id == id)
    }

    pub fn theatre(&self, id: &str) -> Option<usize> {
        self.theatres.iter().position(|t| t.id == id)
    }

    pub fn size_of(&self, n: usize) -> Option<usize> {
        self.sizes.iter().position(|s| s.n == n)
    }

    pub fn ammo_id(&self, id: &str) -> Option<usize> {
        self.ammo.iter().position(|a| a.id == id)
    }

    /// May vehicle `v` stand on terrain `t`?
    pub fn allowed(&self, v: usize, t: usize) -> bool {
        match &self.terrain[t].vehicles {
            Allow::All => true,
            Allow::None => false,
            Allow::Tag(tag) => self.vehicles[v].tags.iter().any(|x| x == tag),
        }
    }

    /// The vehicles that must be unlocked before they can be chosen.
    pub fn unlockable(&self) -> Vec<usize> {
        (0..self.vehicles.len())
            .filter(|&i| self.vehicles[i].unlock)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_data_parses_and_is_consistent() {
        let d = Data::get();
        assert_eq!(
            d.sizes.iter().map(|s| s.n).collect::<Vec<_>>(),
            [8, 10, 12, 14]
        );
        assert_eq!(d.fingerprint.len(), 16);
        let radar = &d.vehicles[d.vehicle("radar").unwrap()];
        assert_eq!(radar.len(), 4);
        assert_eq!(radar.distinct.len(), 4, "an L has four orientations");
        let jeep = &d.vehicles[d.vehicle("jeep").unwrap()];
        assert_eq!(jeep.distinct.len(), 2);
        let cat = &d.vehicles[d.vehicle("snowcat").unwrap()];
        assert_eq!(cat.distinct.len(), 1);
        // Every orientation keeps its cell count and sits at (0, 0).
        for v in &d.vehicles {
            for o in &v.orients {
                assert_eq!(o.len(), v.len());
                assert_eq!(o.iter().map(|c| c.0).min(), Some(0));
                assert_eq!(o.iter().map(|c| c.1).min(), Some(0));
            }
        }
        // The campaign unlocks every theatre and every unlockable vehicle.
        let earned: Vec<&String> = d.missions.iter().flat_map(|m| &m.unlocks).collect();
        for t in d.theatres.iter().skip(1) {
            assert!(
                earned.contains(&&t.unlock),
                "theatre {} is never unlocked",
                t.id
            );
        }
        for v in d.unlockable() {
            assert!(
                earned.contains(&&d.vehicles[v].id),
                "vehicle {} is never unlocked",
                d.vehicles[v].id
            );
        }
        // The shell never runs out; everything else is counted.
        for s in &d.sizes {
            assert_eq!(s.ammo[0], None);
            assert!(s.ammo[1..].iter().all(|c| c.is_some()));
        }
        let cluster = &d.ammo[d.ammo_id("cluster").unwrap()];
        assert_eq!(cluster.pattern.len(), 5);
        assert!(cluster.pattern.contains(&(0, 0)));
        assert!(cluster.pattern.contains(&(0, -1)));
        let ice = d.terrain.iter().position(|t| t.id == "ice").unwrap();
        assert!(d.allowed(d.vehicle("snowcat").unwrap(), ice));
        assert!(!d.allowed(d.vehicle("tank").unwrap(), ice));
    }

    #[test]
    fn new_definitions_need_no_code() {
        // A new terrain, vehicle and theatre in the data files just work.
        let terrain = format!(
            "{TERRAIN}\n[[terrain]]\nid = \"swamp\"\nname = \"SWAMP\"\nlook = \"bog\"\nhides = true\narmour = 3\n"
        );
        let vehicles = format!(
            "{VEHICLES}\n[[vehicle]]\nid = \"hover\"\nname = \"HOVERCRAFT\"\ncells = [\"#.#\", \"###\"]\nsprite = \"hover\"\n"
        );
        let theatres = format!(
            "{THEATRES}\n[[theatre]]\nid = \"marsh\"\nname = \"MARSH\"\nground = \"open\"\nfeatures = [{{ terrain = \"swamp\", kind = \"blobs\", amount = 30 }}]\n"
        );
        let d = Data::parse(&terrain, &vehicles, AMMO, RULES, &theatres, CAMPAIGN).unwrap();
        let hover = &d.vehicles[d.vehicle("hover").unwrap()];
        assert_eq!(hover.len(), 5);
        assert_eq!(hover.distinct.len(), 4);
        assert!(d.theatre("marsh").is_some());
        assert_ne!(d.fingerprint, Data::get().fingerprint);
        // Mistakes are reported, not ignored.
        let bad = format!("{VEHICLES}\n[[vehicle]]\nid = \"x\"\nname = \"X\"\ncells = [\"#?\"]\n");
        assert!(Data::parse(TERRAIN, &bad, AMMO, RULES, THEATRES, CAMPAIGN).is_err());
        let bad = format!("{THEATRES}\n[[theatre]]\nid = \"y\"\nname = \"Y\"\nground = \"lava\"\n");
        assert!(Data::parse(TERRAIN, VEHICLES, AMMO, RULES, &bad, CAMPAIGN).is_err());
    }
}
