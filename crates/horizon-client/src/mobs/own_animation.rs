//! The animations of a content mod's mob that draws its own model (`own_model`, FC's from a
//! GeckoLib mod): keyframes per bone, already in vanilla's model frame (radians, pixels, y
//! down), played as GeckoLib's mods usually play them: `walk` while the mob walks, `idle`
//! otherwise, with the `head` bone turned where the mob looks.
//!
//! The row's `own_model.animations` is `{name: {length, loop, bones: {bone: {rotation,
//! position, scale}}}}`, each channel a list of `[seconds, x, y, z]` in time order, played
//! linearly between keyframes. Rotation and position add to the bone's rest pose, scale
//! multiplies it.

use super::anim::{Poses, State};
use std::collections::HashMap;
use std::sync::{Arc, RwLock};

/// One animation: its length in seconds, whether it loops, and each bone's channels.
#[derive(Debug, Default, PartialEq)]
pub struct Clip {
    pub length: f32,
    pub looped: bool,
    pub bones: Vec<(String, Channels)>,
}

#[derive(Debug, Default, PartialEq)]
pub struct Channels {
    pub rotation: Vec<[f32; 4]>,
    pub position: Vec<[f32; 4]>,
    pub scale: Vec<[f32; 4]>,
}

/// A mob type's clips: `walk` and `idle`, when its model has them.
#[derive(Debug, Default, PartialEq)]
pub struct Clips {
    pub walk: Option<Clip>,
    pub idle: Option<Clip>,
}

static CLIPS: RwLock<Option<HashMap<String, Arc<Clips>>>> = RwLock::new(None);

/// Most keyframes a channel keeps, and most bones a clip animates.
const MAX_KEYS: usize = 512;
const MAX_BONES: usize = 512;

/// Reads a row's `own_model.animations`; None when it has neither clip.
pub fn parse(v: &serde_json::Value) -> Option<Clips> {
    let clip = |name: &str| -> Option<Clip> {
        let c = v.get(name)?;
        let length = c["length"].as_f64().unwrap_or(0.0) as f32;
        let looped = c["loop"].as_bool().unwrap_or(true);
        let bones = c["bones"]
            .as_object()?
            .iter()
            .take(MAX_BONES)
            .map(|(bone, ch)| {
                let keys = |k: &str| -> Vec<[f32; 4]> {
                    let mut out: Vec<[f32; 4]> = ch[k]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .take(MAX_KEYS)
                        .filter_map(|key| {
                            let a = key.as_array()?;
                            let f = |i: usize| a.get(i)?.as_f64().map(|x| x as f32).filter(|x| x.is_finite());
                            Some([f(0)?, f(1)?, f(2)?, f(3)?])
                        })
                        .collect();
                    out.sort_by(|a, b| a[0].total_cmp(&b[0]));
                    out
                };
                (
                    bone.clone(),
                    Channels {
                        rotation: keys("rotation"),
                        position: keys("position"),
                        scale: keys("scale"),
                    },
                )
            })
            .collect();
        Some(Clip {
            length: if length.is_finite() && length > 0.0 { length } else { 0.0 },
            looped,
            bones,
        })
    };
    let clips = Clips {
        walk: clip("walk"),
        idle: clip("idle"),
    };
    (clips.walk.is_some() || clips.idle.is_some()).then_some(clips)
}

/// Remembers (or forgets, with None) the clips of mob type `id`.
pub fn set(id: &str, clips: Option<Clips>) {
    let mut all = CLIPS.write().unwrap_or_else(|e| e.into_inner());
    let all = all.get_or_insert_with(HashMap::new);
    match clips {
        Some(c) => {
            all.insert(id.to_owned(), Arc::new(c));
        }
        None => {
            all.remove(id);
        }
    }
}

fn get(id: &str) -> Option<Arc<Clips>> {
    CLIPS.read().unwrap_or_else(|e| e.into_inner()).as_ref()?.get(id).cloned()
}

/// The value of `keys` at `t` seconds: linear between keyframes, the first before them and
/// the last after them; None without keyframes.
fn sample(keys: &[[f32; 4]], t: f32) -> Option<[f32; 3]> {
    let first = keys.first()?;
    if t <= first[0] {
        return Some([first[1], first[2], first[3]]);
    }
    for w in keys.windows(2) {
        let (a, b) = (w[0], w[1]);
        if t <= b[0] {
            let span = b[0] - a[0];
            let k = if span > 0.0 { (t - a[0]) / span } else { 1.0 };
            return Some(std::array::from_fn(|i| a[i + 1] + (b[i + 1] - a[i + 1]) * k));
        }
    }
    let last = keys.last()?;
    Some([last[1], last[2], last[3]])
}

/// Poses a mob with its own model: the clip its motion picks, then its head toward its look.
pub fn pose(kind: &str, s: &State, poses: &mut Poses) {
    if let Some(clips) = get(kind) {
        let walking = s.speed > 0.05;
        let clip = if walking { clips.walk.as_ref().or(clips.idle.as_ref()) } else { clips.idle.as_ref() };
        if let Some(clip) = clip {
            apply(clip, s.age / 20.0, poses);
        }
    }
    if poses.has("head") {
        let head = poses.get("head");
        head[3] += s.x_rot.to_radians();
        head[4] += s.y_rot.to_radians();
    }
}

fn apply(clip: &Clip, seconds: f32, poses: &mut Poses) {
    let t = if clip.length > 0.0 {
        if clip.looped { seconds.rem_euclid(clip.length) } else { seconds.min(clip.length) }
    } else {
        0.0
    };
    for (bone, ch) in &clip.bones {
        if !poses.has(bone) {
            continue;
        }
        let p = poses.get(bone);
        if let Some(r) = sample(&ch.rotation, t) {
            p[3] += r[0];
            p[4] += r[1];
            p[5] += r[2];
        }
        if let Some(d) = sample(&ch.position, t) {
            p[0] += d[0];
            p[1] += d[1];
            p[2] += d[2];
        }
        if let Some(k) = sample(&ch.scale, t) {
            p[6] *= k[0];
            p[7] *= k[1];
            p[8] *= k[2];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_keyframes_linearly_and_holds_the_ends() {
        let keys = [[0.0, 0.0, 0.0, 0.0], [1.0, 2.0, 4.0, -2.0]];
        assert_eq!(sample(&keys, -1.0), Some([0.0, 0.0, 0.0]));
        assert_eq!(sample(&keys, 0.5), Some([1.0, 2.0, -1.0]));
        assert_eq!(sample(&keys, 3.0), Some([2.0, 4.0, -2.0]));
        assert_eq!(sample(&[], 0.0), None);
    }

    #[test]
    fn reads_walk_and_idle_and_sorts_their_keys() {
        let v = serde_json::json!({
            "walk": {"length": 1.0, "loop": true, "bones": {"leg": {"rotation": [[0.5, 1, 0, 0], [0, 0, 0, 0]]}}},
            "dance": {"length": 1.0, "bones": {}}
        });
        let clips = parse(&v).unwrap();
        assert!(clips.idle.is_none());
        let walk = clips.walk.unwrap();
        assert_eq!(walk.bones[0].0, "leg");
        assert_eq!(walk.bones[0].1.rotation, vec![[0.0, 0.0, 0.0, 0.0], [0.5, 1.0, 0.0, 0.0]]);
        assert!(parse(&serde_json::json!({"dance": {}})).is_none());
    }
}
