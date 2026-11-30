use bevy::prelude::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MatRole {
    Creature,
    Eye,
    Lit,
    Glow,
    Pools,
    Sky,
}

#[derive(Component, Clone, Copy, Debug)]
pub struct StyleRole(pub MatRole);

pub fn skin(mat: &mut StandardMaterial, role: MatRole) {
    match role {
        MatRole::Creature => mat.perceptual_roughness = 0.85,
        MatRole::Eye => {}
        MatRole::Lit | MatRole::Glow => mat.unlit = true,
        MatRole::Pools => {
            mat.unlit = true;
            mat.alpha_mode = AlphaMode::Add;
            mat.cull_mode = None;
        }
        MatRole::Sky => {
            mat.unlit = true;
            mat.fog_enabled = false;
            mat.cull_mode = None;
        }
    }
}

pub fn make_material(role: MatRole) -> StandardMaterial {
    let mut m = StandardMaterial {
        base_color: match role {
            MatRole::Pools => Color::linear_rgba(1.0, 1.0, 1.0, 0.0),
            MatRole::Sky => Color::BLACK,
            _ => Color::WHITE,
        },
        ..default()
    };
    skin(&mut m, role);
    m
}

pub fn skin_fresh(fresh: Query<(&StyleRole, &MeshMaterial3d<StandardMaterial>), Added<StyleRole>>, mut mats: ResMut<Assets<StandardMaterial>>) {
    for (role, h) in &fresh {
        if let Some(mut m) = mats.get_mut(&h.0) {
            skin(&mut m, role.0);
        }
    }
}
