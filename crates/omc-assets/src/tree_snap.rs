//! Optional OMC addition to OpenMTM2's track-build.js. A facing tree and its trunk
//! can be separate SIT records. Only adjust the final draw transform, never the SIT,
//! collision geometry, terrain keepouts or the other users of a shared model.

use crate::render_data::{Model, ObjectKind, RenderData};
use crate::sim_data::CollisionBox;
use std::collections::HashMap;

// The largest observed stock offset is 4.42 ft. Avoid pulling scenery across a road.
const REACH: f64 = 5.0;

fn tree(model: &Model, render: &RenderData) -> bool {
    // Add-ons often reuse a stock texture under a different BIN name.
    let names = std::iter::once(&model.name).chain(&model.texture_names)
        .map(|n| n.to_ascii_uppercase()).collect::<Vec<_>>().join(" ");
    if ["SIGN", "CHECK", "CHK", "DRAG", "STLITE", "STREET", "CACTUS", "POLE"].iter().any(|s| names.contains(s)) {
        return false;
    }
    if ["TREE", "PINE", "PALM", "SPRUCE", "BIRCH", "OAK", "WILLOW", "CEDAR", "TP8TR1", "TP8TR2", "NISTR"]
        .iter().any(|s| names.contains(s)) {
        return true;
    }
    // For unnamed custom art, look for a narrow stem under a broad, broken canopy.
    // Only sample single-texture cards, within their mapped texture rectangle.
    let [mesh] = model.meshes.as_slice() else { return false };
    let Some(tex) = mesh.texture.and_then(|id| render.textures.get(id)) else { return false };
    if !tex.has_alpha || tex.width == 0 || tex.height == 0 { return false }
    let (mut left, mut right, mut top, mut bottom) = (1f32, 0f32, 1f32, 0f32);
    for uv in mesh.uvs.chunks_exact(2) {
        left = left.min(uv[0]);
        right = right.max(uv[0]);
        top = top.min(uv[1]);
        bottom = bottom.max(uv[1]);
    }
    if right <= left || bottom <= top { return false }
    let row = |v: f32| {
        let y = ((top + v * (bottom - top)) * tex.height as f32) as usize;
        let mut ink = 0;
        let mut runs = 0;
        let mut last = false;
        for i in 0..64 {
            let u = left + (i as f32 + 0.5) * (right - left) / 64.0;
            let x = (u * tex.width as f32) as usize;
            let opaque = x < tex.width as usize && y < tex.height as usize
                && tex.rgba[(y * tex.width as usize + x) * 4 + 3] >= 128;
            ink += opaque as usize;
            runs += (opaque && !last) as usize;
            last = opaque;
        }
        (ink, runs)
    };
    let stem = [0.92, 0.95, 0.97].into_iter().filter(|&v| matches!(row(v), (1..=16, 1..=2))).count();
    stem >= 2 && [0.3, 0.45, 0.6].into_iter().any(|v| matches!(row(v), (21.., 2..)))
}

fn trunk(b: &CollisionBox) -> bool {
    let Some([length, width, height]) = b.size_ft else { return false };
    b.model_name.is_empty() && b.box_type == 0.0 && b.mass == 0.0 && b.bvel.is_none()
        && b.theta == 0.0 && b.phi == 0.0 && width > 0.0 && length > 0.0
        && height > width.max(length) && width.max(length) <= 2.0 * width.min(length)
}

pub(crate) fn snap(render: &mut RenderData, boxes: &[CollisionBox]) {
    let world = render.world_ft;
    if world < 3.0 * REACH || !world.is_finite() { return }
    // Equal buckets keep the two sides of the world seam adjacent.
    let cells = (world / REACH).floor() as i32;
    let cell = |x: f64| ((x.rem_euclid(world) / world * cells as f64) as i32).rem_euclid(cells);
    let nearest = |d: f64| d - world * (d / world).round();
    let mut grid = HashMap::<_, Vec<_>>::new();
    for b in boxes.iter().filter(|b| trunk(b)) {
        let [x, _, z] = b.position_ft;
        grid.entry((cell(x), cell(z))).or_default().push(b);
    }
    if grid.is_empty() { return }
    let mut trees = HashMap::new();
    let mut matches = Vec::new();
    let mut owners = HashMap::new();
    for (i, o) in render.objects.iter().enumerate() {
        if !o.billboard || o.kind != ObjectKind::Box(8) || o.moving { continue }
        if !*trees.entry(o.model).or_insert_with(|| tree(&render.models[o.model], render)) { continue }
        let Some(bounds) = render.models[o.model].bounds else { continue };
        let [x, y, z] = [o.matrix[12] as f64, o.matrix[13] as f64, -o.matrix[14] as f64];
        let foot = y + bounds.min[1];
        let mut candidates = (-1..=1).flat_map(|dx| (-1..=1).map(move |dz| (dx, dz)))
            .filter_map(|(dx, dz)| grid.get(&((cell(x) + dx).rem_euclid(cells), (cell(z) + dz).rem_euclid(cells))))
            .flatten().filter_map(|b| {
                let [bx, by, bz] = b.position_ft;
                let dx = nearest(bx - x);
                let dz = nearest(bz - z);
                let bottom = by - b.size_ft?[2] * 0.5;
                (dx*dx + dz*dz <= REACH*REACH && (bottom - foot).abs() <= REACH)
                    .then_some((b.sit_index, x + dx, z + dz))
            });
        let Some((id, tx, tz)) = candidates.next() else { continue };
        if candidates.next().is_some() { continue }
        // Some tracks duplicate the same tree at exactly the same position.
        let owner = owners.entry(id).or_insert(Some([x, y, z]));
        if *owner != Some([x, y, z]) { *owner = None; }
        matches.push((i, id, tx, tz));
    }
    for (i, id, x, z) in matches {
        if owners[&id].is_some() {
            let m = &mut render.objects[i].matrix;
            m[12] = x as f32;
            m[14] = -z as f32;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render_data::{Bounds, PlacedObject};

    fn scene() -> (RenderData, CollisionBox) {
        let model = Model {
            name: "custom_palm.bin".into(),
            bounds: Some(Bounds { min: [-8., -12., 0.], max: [8., 12., 0.] }),
            ..Default::default()
        };
        let object = PlacedObject {
            model: 0, kind: ObjectKind::Box(8), sit_index: Some(1), billboard: true, forest: false,
            moving: false, crush_car: None, frame_seconds: None, far: None,
            matrix: crate::render_data::to_scene_matrix(&[1.,0.,0.,0.,1.,0.,0.,0.,1.], &[1., 12., 4.]),
        };
        let b = CollisionBox { position_ft: [8191., 5., 7.], size_ft: Some([2., 2., 10.]), ..Default::default() };
        (RenderData { models: vec![model], objects: vec![object], world_ft: 8192., ..Default::default() }, b)
    }

    #[test]
    fn snap_across_world_seam_preserves_height_and_world_copy() {
        let (mut render, b) = scene();
        snap(&mut render, &[b]);
        assert_eq!(render.objects[0].matrix[12..15], [-1., 12., -7.]);
    }

    #[test]
    fn skip_ambiguous_and_unrelated_props() {
        let (mut render, b) = scene();
        let original = render.objects[0].matrix;
        let other = CollisionBox { sit_index: 2, position_ft: [2., 5., 3.], ..b.clone() };
        snap(&mut render, &[b.clone(), other]);
        assert_eq!(render.objects[0].matrix, original);
        let mut second = render.objects[0].clone();
        second.matrix[12] = 0.;
        render.objects.push(second);
        snap(&mut render, std::slice::from_ref(&b));
        assert_eq!(render.objects[0].matrix, original);
        assert_eq!(render.objects[1].matrix[12], 0.);
        render.objects.pop();
        render.models[0].name = "STREET.BIN".into();
        snap(&mut render, &[b]);
        assert_eq!(render.objects[0].matrix, original);
    }

    #[test]
    fn reject_distant_elevated_moving_and_modeled_boxes() {
        let (mut render, b) = scene();
        let original = render.objects.clone();
        for other in [
            CollisionBox { position_ft: [7., 5., 4.], ..b.clone() },
            CollisionBox { position_ft: [1., 11., 4.], ..b.clone() },
            CollisionBox { bvel: Some([1., 0., 0.]), ..b.clone() },
            CollisionBox { model_name: "POST.BIN".into(), ..b.clone() },
            CollisionBox { size_ft: Some([8., 2., 10.]), ..b.clone() },
        ] {
            snap(&mut render, &[other]);
            assert_eq!(render.objects, original);
        }
    }

    #[test]
    fn anonymous_addon_tree_and_duplicate_share_one_trunk() {
        use crate::render_data::{ArtSource, ModelMesh, Texture};
        let (mut render, b) = scene();
        let m = &mut render.models[0];
        m.name = "XYZ001.BIN".into();
        m.meshes.push(ModelMesh { texture: Some(0), uvs: vec![0., 0., 1., 1., 1., 0.], ..Default::default() });
        let mut rgba = vec![0; 64 * 64 * 4];
        for y in 0..64 {
            for x in 0..64 {
                let visible = if y < 50 { (8..28).contains(&x) || (32..56).contains(&x) } else { (29..35).contains(&x) };
                if visible { rgba[(y * 64 + x) * 4 + 3] = 255; }
            }
        }
        render.textures.push(Texture {
            name: "XYZ001.RAW".into(), width: 64, height: 64, rgba, source: ArtSource::Generated, has_alpha: true,
        });
        let mut duplicate = render.objects[0].clone();
        duplicate.sit_index = Some(2);
        render.objects.push(duplicate);
        snap(&mut render, &[b]);
        for object in render.objects { assert_eq!(object.matrix[12..15], [-1., 12., -7.]); }
    }
}
