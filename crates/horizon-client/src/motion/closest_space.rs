//! `LocalPlayer.moveTowardsClosestSpace`: the push out of a wall the player's body is in. The
//! game's player, its replay of each guest, and a flag window played again all take it from here.
use crate::{collisions::SceneCollisions, motion::PlayerMotion, world::World};
use horizon_core::{
    geometry::{Aabb, Axis, ShapeOp, Vec3, VoxelShape},
    position::BlockPos,
};
use horizon_world::suffocation::SuffocationRegistry;

/// `LocalPlayer.moveTowardsClosestSpace` at the body's four corners (aiStep, unless a spectator or a
/// passenger): a corner inside a suffocating block sets a 0.1 speed towards the nearest side that is
/// free, on that side's axis; a later corner overwrites an earlier one.
///
/// Mirrors Vanilla's `LocalPlayer.suffocatesAt` (`CollisionGetter.collidesWithSuffocatingBlock`):
/// each block is judged by its own suffocation predicate (`SuffocationRegistry`, covering `#causes_suffocation`,
/// closed shulker boxes, retracted pistons, short suffocating blocks like soul sand/mud/farmland/dirt path,
/// and dynamic `BlockEntityShapes`) and its collision shape must actually intersect the deflated column box,
/// outside the player's collision exclusions (arismoko/horizon#3717).
pub fn closest_space_nudge(
    p: &PlayerMotion,
    world: &World,
    suffocation: &SuffocationRegistry<'_>,
) -> [Option<f64>; 2] {
    let mut out = [None; 2];
    let body = p.bounds();
    let (min_y, max_y) = (body.min(Axis::Y) + 1.0e-7, body.max(Axis::Y) - 1.0e-7);
    if !min_y.is_finite() || !max_y.is_finite() || min_y >= max_y {
        return out;
    }
    let y_lo = min_y.floor() as i32 - 1;
    let y_hi = max_y.ceil() as i32 + 1;
    let collision = suffocation.collisions();
    let mut scene = SceneCollisions {
        world,
        binding: collision,
        subject: None,
    };
    let mut suffocates_at = |x: i32, z: i32| {
        let test_area = Aabb::new(
            Vec3::new(f64::from(x) + 1.0e-7, min_y, f64::from(z) + 1.0e-7),
            Vec3::new(f64::from(x + 1) - 1.0e-7, max_y, f64::from(z + 1) - 1.0e-7),
        );
        let mut test_shape: Option<VoxelShape> = None;
        for y in y_lo..=y_hi {
            if p.collision_exclusions.spares(BlockPos::new(x, y, z)) {
                continue;
            }
            let state = world.block(x, y, z);
            let is_suffocating = match suffocation.constant(state) {
                Some(false) => false,
                Some(true) => true,
                None => suffocation
                    .is_suffocating(&mut scene, state, [x, y, z])
                    .unwrap_or(false),
            };
            if !is_suffocating {
                continue;
            }
            let Ok(shape) = collision.collision_shape(&mut scene, state, [x, y, z]) else {
                continue;
            };
            if shape.is_empty() {
                continue;
            }
            let target = match test_shape.as_ref() {
                Some(existing) => existing,
                None => match VoxelShape::from_box(test_area) {
                    Ok(built) => test_shape.insert(built),
                    Err(_) => return false,
                },
            };
            if shape
                .moved(Vec3::new(f64::from(x), f64::from(y), f64::from(z)))
                .join_is_not_empty(target, ShapeOp::AND)
                .unwrap_or(false)
            {
                return true;
            }
        }
        false
    };
    let side = f64::from(p.dimensions.width) * 0.35;
    let (px, pz) = (p.position.x, p.position.z);
    for (x, z) in [
        (px - side, pz + side),
        (px - side, pz - side),
        (px + side, pz - side),
        (px + side, pz + side),
    ] {
        let (bx, bz) = (x.floor() as i32, z.floor() as i32);
        if !suffocates_at(bx, bz) {
            continue;
        }
        let (xd, zd) = (x - f64::from(bx), z - f64::from(bz));
        // WEST, EAST, NORTH, SOUTH: (axis, step, distance to that edge).
        let mut closest = 1.797_693_134_862_315_7e308; // Double.MAX_VALUE
        let mut chosen = None;
        for (axis, step, distance) in [(0, -1, xd), (0, 1, 1.0 - xd), (1, -1, zd), (1, 1, 1.0 - zd)]
        {
            let (nx, nz) = if axis == 0 {
                (bx + step, bz)
            } else {
                (bx, bz + step)
            };
            if distance < closest && !suffocates_at(nx, nz) {
                closest = distance;
                chosen = Some((axis, step));
            }
        }
        if let Some((axis, step)) = chosen {
            out[axis] = Some(0.1 * f64::from(step));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::block_entity_anim::{Shulker, ShulkerStatus};

    #[test]
    fn suffocating_full_partial_and_dynamic_blocks_match_vanilla_push_out() {
        let Some(fixture) = crate::test_fixtures::vanilla() else {
            return;
        };
        let (assets, render, resources) = (&fixture.assets, &fixture.render, &fixture.motion);

        // Full and short suffocating blocks push out when overlapping their collision shape,
        // and do not push out when standing on top of their top face.
        for (block_name, top_y) in [
            ("minecraft:stone", 65.0),
            ("minecraft:blue_shulker_box", 65.0),
            ("minecraft:soul_sand", 64.875),
            ("minecraft:mud", 64.875),
            ("minecraft:farmland", 64.9375),
            ("minecraft:dirt_path", 64.9375),
        ] {
            let mut world = World::test_scene(assets, render, 1).unwrap();
            let state = assets.registry.default_state(block_name).unwrap();
            world.set(10, 64, 10, state).unwrap();
            if block_name.ends_with("shulker_box") {
                world.shulkers.insert([10, 64, 10], Shulker::default());
            }
            let inside = PlayerMotion::new(resources, Vec3::new(10.6, 64.0, 10.5)).unwrap();
            assert_eq!(
                closest_space_nudge(&inside, &world, &fixture.suffocation),
                [Some(0.1), Some(-0.1)],
                "{block_name} should push an overlapping body out along nearest free faces"
            );
            let on_top = PlayerMotion::new(resources, Vec3::new(10.6, top_y, 10.5)).unwrap();
            assert_eq!(
                closest_space_nudge(&on_top, &world, &fixture.suffocation),
                [None, None],
                "{block_name} must not push a body standing cleanly on top ({top_y})"
            );
        }

        // Retracted piston suffocates; extended piston does not.
        {
            let mut world = World::test_scene(assets, render, 1).unwrap();
            let retracted = assets
                .registry
                .id_by_properties(
                    "minecraft:piston",
                    &[("extended", "false"), ("facing", "north")],
                )
                .unwrap();
            let extended = assets
                .registry
                .id_by_properties(
                    "minecraft:piston",
                    &[("extended", "true"), ("facing", "north")],
                )
                .unwrap();
            let inside = PlayerMotion::new(resources, Vec3::new(10.6, 64.0, 10.5)).unwrap();
            world.set(10, 64, 10, retracted).unwrap();
            assert_eq!(
                closest_space_nudge(&inside, &world, &fixture.suffocation),
                [Some(0.1), Some(-0.1)],
                "retracted piston pushes out"
            );
            world.set(10, 64, 10, extended).unwrap();
            assert_eq!(
                closest_space_nudge(&inside, &world, &fixture.suffocation),
                [None, None],
                "extended piston does not suffocate"
            );
        }

        // Opened shulker box and non-suffocating blocks (glass, leaves, slabs, trapdoors)
        // must not push out.
        {
            let mut world = World::test_scene(assets, render, 1).unwrap();
            let shulker = assets
                .registry
                .default_state("minecraft:blue_shulker_box")
                .unwrap();
            world.set(10, 64, 10, shulker).unwrap();
            world.shulkers.insert(
                [10, 64, 10],
                Shulker {
                    status: ShulkerStatus::Opened,
                    progress: 1.0,
                    progress_old: 1.0,
                    open_count: 1,
                },
            );
            let inside = PlayerMotion::new(resources, Vec3::new(10.6, 64.0, 10.5)).unwrap();
            assert_eq!(
                closest_space_nudge(&inside, &world, &fixture.suffocation),
                [None, None],
                "opened shulker box does not suffocate"
            );
        }
        for non_suffocating in [
            "minecraft:glass",
            "minecraft:oak_leaves",
            "minecraft:oak_slab",
            "minecraft:oak_trapdoor",
        ] {
            let mut world = World::test_scene(assets, render, 1).unwrap();
            let state = assets.registry.default_state(non_suffocating).unwrap();
            world.set(10, 64, 10, state).unwrap();
            let inside = PlayerMotion::new(resources, Vec3::new(10.6, 64.0, 10.5)).unwrap();
            assert_eq!(
                closest_space_nudge(&inside, &world, &fixture.suffocation),
                [None, None],
                "{non_suffocating} must not push out"
            );
        }
    }
}
