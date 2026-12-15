//! OMC addition to OpenMTM2's track-scene.js. Estimate the foot of a transparent
//! facing card from its mapped alpha, so it stays put when the card turns.
use omc_assets::render_data::{Model, ModelMesh, Texture};
use omc_render::PlacedModel;

fn median(values: &mut [f32]) -> Option<f32> {
    if values.is_empty() { return None }
    values.sort_unstable_by(f32::total_cmp);
    Some((values[(values.len() - 1) / 2] + values[values.len() / 2]) * 0.5)
}

// Recover the mapped rectangle, including cropped textures, reversed axes and
// subdivided cards. A BIN can have two nearly coincident faces with different Z.
fn axis(mesh: &ModelMesh, axis: usize) -> Option<(f32, f32, f32, f32)> {
    // The facing shader points local +Z at the camera. A mirrored reverse
    // face can otherwise cancel out the front face's UV direction.
    let front = |p: &[f32]| (p[3] - p[0]) * (p[7] - p[1]) > (p[6] - p[0]) * (p[4] - p[1]);
    let has_front = mesh.positions.chunks_exact(9).any(front);
    let pairs = || mesh.positions.chunks_exact(3).zip(mesh.uvs.chunks_exact(2)).enumerate()
        .filter(|(i, _)| !has_front || front(&mesh.positions[i / 3 * 9..]))
        .map(|(_, (p, uv))| (p[axis], uv[axis]));
    let (lo, hi) = pairs().fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), (x, _)| (a.min(x), b.max(x)));
    let edge = |end| median(&mut pairs().filter_map(|(x, u)| (x == end).then_some(u)).collect::<Vec<_>>());
    let (u, v) = (edge(lo)?, edge(hi)?);
    (hi > lo && u != v && (0.0..=1.0).contains(&u) && (0.0..=1.0).contains(&v)).then_some((lo, hi, u, v))
}

fn foot(mesh: &ModelMesh, textures: &[Texture]) -> Option<(f32, f32)> {
    let tex = textures.get(mesh.texture?)?;
    if mesh.positions.len() % 9 != 0 || mesh.uvs.len() != mesh.positions.len() / 3 * 2 { return None }
    if !(mesh.cutout || mesh.blended) || tex.width == 0 || tex.height == 0 { return None }
    let (x0, x1, left, right) = axis(mesh, 0)?;
    let (y0, y1, bottom, top) = axis(mesh, 1)?;
    let (w, h) = (tex.width as usize, tex.height as usize);
    let (left, right) = (left * w as f32, right * w as f32);
    let start = (left.min(right) - 0.5).ceil() as usize;
    let end = (left.max(right) + 0.5).floor() as usize;
    let first = (top.min(bottom) * h as f32).round_ties_even() as usize;
    let last = (top.max(bottom) * h as f32).round_ties_even() as usize;
    if start >= end || first >= last || end > w || last > h { return None }
    let mut ink = Vec::new();
    let mut rows = Vec::new();
    let mut transparent = false;
    for i in 0..last - first {
        let y = if top < bottom { first + i } else { last - 1 - i };
        let pixels = tex.rgba.get((y * w + start) * 4..(y * w + end) * 4)?;
        ink.clear();
        for (x, p) in pixels.chunks_exact(4).enumerate() {
            if p[3] >= 128 { ink.push((start + x) as f32 + 0.5) } else { transparent = true }
        }
        // Already sorted in texture order. Keep a single vote per scanline.
        let n = ink.len();
        rows.push((n > 0).then(|| ((ink[(n - 1) / 2] + ink[n / 2]) * 0.5, ink[n - 1] - ink[0] + 1.0)));
    }
    if !transparent { return None }
    let last_ink = rows.iter().rposition(Option::is_some)?;
    let rows = &rows[..=last_ink];
    let band = |slice: &[Option<(f32, f32)>]| -> Option<(f32, f32)> {
        let (mut centers, mut spans): (Vec<_>, Vec<_>) = slice.iter().flatten().copied().unzip();
        Some((median(&mut centers)?, median(&mut spans)?))
    };
    // Prefer 5-10% above the base to avoid flared roots. If branches make
    // that strip much wider than the lowest 5%, use the lower strip instead.
    let split = rows.len() * 95 / 100;
    let lower = band(&rows[split..])?;
    let upper = band(&rows[rows.len() * 90 / 100..split]);
    let (u, _) = upper.filter(|&(_, span)| span <= 2.0 * lower.1).unwrap_or(lower);
    let x = x0 + (u - left) / (right - left) * (x1 - x0);
    let y = y0 + (last - first - 1 - last_ink) as f32 / (last - first) as f32 * (y1 - y0);
    Some((y, x))
}

fn offset(model: &Model, textures: &[Texture]) -> Option<f32> {
    let b = model.bounds?;
    let height = b.max[1] - b.min[1];
    let width = b.max[0] - b.min[0];
    if b.max[2] - b.min[2] > 0.05 * height.min(width) { return None }
    let (_, x) = model.meshes.iter().filter_map(|mesh| foot(mesh, textures)).min_by(|a, b| a.0.total_cmp(&b.0))?;
    Some(-x)
}

pub(crate) fn center(draw: &mut PlacedModel, model: &Model, textures: &[Texture]) {
    let Some(dx) = offset(model, textures) else { return };
    let shift = |positions: &mut [f32]| {
        for x in positions.iter_mut().step_by(3) { *x += dx; }
    };
    shift(&mut draw.mesh.positions);
    if let Some(animation) = &mut draw.keyframes {
        for (positions, _) in &mut animation.frames { shift(positions); }
    }
}

/// Center the facing draw only once, for all its placements. Other uses of the
/// model and all physics keep their original vertex coordinates.
pub(crate) fn center_facing(draw: &mut PlacedModel, model: &Model, textures: &[Texture], enabled: bool) {
    if enabled && draw.facing && draw.placements.is_empty() {
        center(draw, model, textures);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use omc_assets::render_data::{ArtSource, Bounds};
    use omc_assets::track::{build_track, BuildOptions};

    fn card() -> (Model, Texture) {
        let mesh = ModelMesh {
            texture: Some(0), cutout: true,
            positions: vec![-4.,10.,0., -4.,-10.,0., 4.,-10.,0., -4.,10.,0., 4.,-10.,0., 4.,10.,0.],
            uvs: vec![0.,0., 0.,1., 1.,1., 0.,0., 1.,1., 1.,0.], ..Default::default()
        };
        let model = Model {
            bounds: Some(Bounds { min: [-4.,-10.,0.], max: [4.,10.,0.] }),
            meshes: vec![mesh], ..Default::default()
        };
        let texture = Texture { name: String::new(), width: 8, height: 20, rgba: vec![0; 8*20*4], source: ArtSource::Generated, has_alpha: true };
        (model, texture)
    }

    #[test]
    fn base_ignores_branches_and_root_flare() {
        let (model, mut t) = card();
        for y in 0..20 {
            for x in 1..3 { t.rgba[(8*y+x) * 4+3] = 255; }
        }
        t.rgba[19*32..].fill(255);
        assert_eq!(offset(&model, &[t.clone()]), Some(2.));
        t.rgba[18*32..].fill(255);
        t.rgba[19*32..].fill(0);
        t.rgba[19*32+4..19*32+12].fill(255);
        assert_eq!(offset(&model, &[t]), Some(2.));
    }

    #[test]
    fn mirrored_atlas_crop_and_empty_margins() {
        let (mut model, mut t) = card();
        model.meshes[0].uvs = vec![0.75,0., 0.75,1., 0.25,1., 0.75,0., 0.25,1., 0.25,0.];
        for y in 2..17 {
            for x in [0, 1, 2, 3] { t.rgba[(8*y+x) * 4+3] = 255; }
        }
        assert_eq!(offset(&model, &[t]), Some(-2.));
    }

    #[test]
    fn reverse_face_does_not_cancel_the_front() {
        let (mut model, mut t) = card();
        let mesh = &mut model.meshes[0];
        let reversed: Vec<_> = mesh.positions.chunks_exact(3).rev().flatten().copied().collect();
        mesh.positions.extend(reversed);
        mesh.uvs.extend_from_within(..);
        for y in 0..20 { t.rgba[(8*y+1) * 4+3] = 255; }
        assert_eq!(offset(&model, &[t]), Some(2.5));
    }

    #[test]
    fn skip_opaque_empty_and_volumetric_models() {
        let (mut model, mut t) = card();
        assert_eq!(offset(&model, &[t.clone()]), None);
        t.rgba.fill(255);
        assert_eq!(offset(&model, &[t.clone()]), None);
        model.bounds.as_mut().unwrap().max[2] = 2.;
        t.rgba[..16].fill(0);
        assert_eq!(offset(&model, &[t]), None);
    }

    #[test]
    fn the_same_shift_reaches_all_animation_frames_without_editing_the_source() {
        use omc_render::keyframed::Keyframes;
        let (model, mut t) = card();
        for y in 0..20 { t.rgba[(8 * y + 1) * 4 + 3] = 255; }
        let source = model.meshes[0].positions.clone();
        let mut draw = PlacedModel::default();
        draw.mesh.positions = source.clone();
        draw.keyframes = Some(Keyframes {
            frames: vec![(vec![1., 2., 3.], vec![]), (vec![-1., 4., 5.], vec![])],
            frame_seconds: Some(0.1), crush_car: None,
        });
        center(&mut draw, &model, &[t]);
        assert_eq!(model.meshes[0].positions, source);
        assert_eq!(&draw.mesh.positions[..3], &[-1.5, 10., 0.]);
        let frames = draw.keyframes.unwrap().frames;
        assert_eq!(frames[0].0, [3.5, 2., 3.]);
        assert_eq!(frames[1].0, [1.5, 4., 5.]);
    }

    #[test]
    fn disabled_or_placed_facing_draws_are_left_alone() {
        use omc_render::Placement;
        let (model, mut t) = card();
        for y in 0..20 { t.rgba[(8 * y + 1) * 4 + 3] = 255; }
        let mut draw = PlacedModel { facing: true, ..Default::default() };
        draw.mesh.positions = model.meshes[0].positions.clone();
        let original = draw.mesh.positions.clone();
        center_facing(&mut draw, &model, &[t.clone()], false);
        assert_eq!(draw.mesh.positions, original);
        center_facing(&mut draw, &model, &[t.clone()], true);
        assert_eq!(&draw.mesh.positions[..3], &[-1.5, 10., 0.]);
        let mut placed = PlacedModel {
            facing: true,
            placements: vec![Placement { matrix: [0.0; 16], sit_index: None, local_scale: [1.0; 3] }],
            ..Default::default()
        };
        placed.mesh.positions = original.clone();
        center_facing(&mut placed, &model, &[t], true);
        assert_eq!(placed.mesh.positions, original);
    }

    #[test]
    fn local_facing_art_is_stable_after_one_correction() {
        let folder = crate::game_folder::dev_folder();
        if !folder.join("POD.INI").is_file() { return }
        let pods = omc_assets::install::mount_install(&folder).unwrap().pods;
        for track in ["TPARK", "AZTEC", "CRAZY98", "ALASKA", "GRAVEY", "MAIN", "AUSSIE"] {
            let sit = format!("WORLD\\{track}.SIT");
            if pods.read(&sit).unwrap().is_none() { continue }
            let r = build_track(&pods, &sit, &BuildOptions::default()).unwrap().render;
            let ids: std::collections::BTreeSet<_> = r.objects.iter().filter(|o| o.billboard).map(|o| o.model).collect();
            for id in ids {
                let mut m = r.models[id].clone();
                let dx = offset(&m, &r.textures);
                println!("CENTER {track} {} {dx:?}", m.name);
                if let Some(dx) = dx {
                    for mesh in &mut m.meshes {
                        for x in mesh.positions.iter_mut().step_by(3) { *x += dx; }
                    }
                    assert!(offset(&m, &r.textures).unwrap().abs() < 0.001);
                }
            }
        }
    }
}
