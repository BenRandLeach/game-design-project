use crate::GameState;
use crate::server::{IsHost, ServerSocket, check_if_players_exist};
use bevy::prelude::*;
use std::hash::{BuildHasher, Hasher};

// Tuning. A gust starts roughly every 30 seconds: the calm before it plus the gust itself
const CALM_MIN_SECS: f32 = 20.0;
const CALM_MAX_SECS: f32 = 30.0;
// The first gust comes sooner, a match can be over in under a minute
const FIRST_CALM_MIN_SECS: f32 = 10.0;
const FIRST_CALM_MAX_SECS: f32 = 15.0;
const GUST_SECS: f32 = 5.0;
// Force on a body, so a mass of 1.0 accelerates this much in px/s^2. Keep it well under gravity *
// friction (980 * 0.25 = 245), or blocks slide off the base by themselves.
const WIND_FORCE: f32 = 60.0;
// Bullet bills fly slowly for a long time, at full force a headwind would turn them around
const BULLET_BILL_WIND_SCALE: f32 = 0.25;

const ARROW_SIZE: Vec2 = Vec2::new(96.0, 64.0);

/// The real wind. Only the host changes it, clients are told about it through ClientWind.
#[derive(Resource)]
pub struct Wind {
    /// -1 blows left, 1 blows right, 0 is calm
    direction: i8,
    secs_left: f32, // Until the current gust or calm ends
}

impl Default for Wind {
    fn default() -> Self {
        Wind {
            direction: 0,
            secs_left: random_between(FIRST_CALM_MIN_SECS, FIRST_CALM_MAX_SECS),
        }
    }
}

impl Wind {
    pub fn direction(&self) -> i8 {
        self.direction
    }

    /// Sideways force on a body right now
    pub fn force(&self, bullet_bill: bool) -> f32 {
        let scale = if bullet_bill {
            BULLET_BILL_WIND_SCALE
        } else {
            1.0
        };
        self.direction as f32 * WIND_FORCE * scale
    }

    fn tick(&mut self, dt: f32) {
        self.secs_left -= dt;
        if self.secs_left > 0.0 {
            return;
        }
        if self.direction == 0 {
            self.direction = if random_unit() < 0.5 { -1 } else { 1 };
            self.secs_left = GUST_SECS;
        } else {
            self.direction = 0;
            self.secs_left = random_between(CALM_MIN_SECS, CALM_MAX_SECS);
        }
    }
}

/// What the server last said the wind is doing. Only used to draw the arrow.
#[derive(Resource, Default)]
pub struct ClientWind(pub i8);

#[derive(Component)]
struct WindArrow;

pub struct WindPlugin;
impl Plugin for WindPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Wind>()
            .init_resource::<ClientWind>()
            .add_systems(OnEnter(GameState::Game), (reset_wind, spawn_wind_arrow))
            .add_systems(OnExit(GameState::Game), reset_wind)
            .add_systems(
                FixedUpdate,
                tick_wind
                    .before(crate::physics::simulate)
                    .run_if(in_state(GameState::Game))
                    .run_if(resource_exists::<IsHost>.and_then(check_if_players_exist)),
            )
            .add_systems(
                FixedUpdate,
                // Sent every tick like money, so a lost packet doesn't matter
                do_send_wind
                    .after(tick_wind)
                    .run_if(resource_exists::<ServerSocket>.and_then(check_if_players_exist)),
            )
            .add_systems(Update, update_wind_arrow.run_if(in_state(GameState::Game)));
    }
}

// Between 0 and 1. RandomState is seeded randomly, which saves depending on the rand crate.
fn random_unit() -> f32 {
    let bits = std::hash::RandomState::new().build_hasher().finish();
    (bits >> 40) as f32 / (1u64 << 24) as f32
}

fn random_between(min: f32, max: f32) -> f32 {
    min + (max - min) * random_unit()
}

fn reset_wind(mut wind: ResMut<Wind>, mut client_wind: ResMut<ClientWind>) {
    *wind = Wind::default();
    client_wind.0 = 0;
}

fn tick_wind(time: Res<Time>, mut wind: ResMut<Wind>) {
    wind.tick(time.delta_secs());
}

fn do_send_wind(
    server: Res<ServerSocket>,
    player1: Res<crate::server::Player1Address>,
    player2: Res<crate::server::Player2Address>,
    wind: Res<Wind>,
) {
    let msg = wind_message(wind.direction());
    for addr in [player1.0, player2.0].into_iter().flatten() {
        if let Err(e) = server.send_to(msg.as_bytes(), addr) {
            println!("server couldnt send wind to {addr}: {e}");
        }
    }
}

fn wind_message(direction: i8) -> String {
    format!("W,{direction}")
}

/// Reads the direction out of a "W,direction" message
pub fn parse_wind(bytes: &[u8]) -> Option<i8> {
    let text = std::str::from_utf8(bytes).ok()?;
    let direction = text.strip_prefix("W,")?.trim().parse::<i8>().ok()?;
    (-1..=1).contains(&direction).then_some(direction)
}

fn spawn_wind_arrow(mut commands: Commands, asset_server: Res<AssetServer>) {
    commands
        .spawn((
            // Full width row, so the arrow stays centered at any window size
            Node {
                position_type: PositionType::Absolute,
                top: px(16),
                left: px(0),
                width: percent(100),
                justify_content: JustifyContent::Center,
                ..default()
            },
            DespawnOnExit(GameState::Game),
        ))
        .with_children(|parent| {
            parent.spawn((
                ImageNode::new(asset_server.load("WindArrow.png")),
                Node {
                    width: px(ARROW_SIZE.x),
                    height: px(ARROW_SIZE.y),
                    ..default()
                },
                Visibility::Hidden,
                WindArrow,
            ));
        });
}

fn update_wind_arrow(
    wind: Res<ClientWind>,
    mut arrow: Query<(&mut ImageNode, &mut Visibility), With<WindArrow>>,
) {
    for (mut image, mut visibility) in &mut arrow {
        if wind.0 == 0 {
            visibility.set_if_neq(Visibility::Hidden);
            continue;
        }
        visibility.set_if_neq(Visibility::Inherited);
        // The image points right
        let flip = wind.0 < 0;
        if image.flip_x != flip {
            image.flip_x = flip;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::{BeingPlaced, Block, BulletBill};
    use crate::physics::{AngularVelocity, Velocity, simulate};
    use crate::side::Side;
    use std::time::Duration;

    const DT: f32 = 1.0 / 64.0;
    const BASE_Y: f32 = -crate::WIN_H / 2.0 + 20.0;

    fn blowing(direction: i8) -> Wind {
        Wind {
            direction,
            secs_left: GUST_SECS,
        }
    }

    fn physics_app(wind: Wind) -> App {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Image>()
            .insert_resource(wind);
        app
    }

    fn body(app: &mut App, pos: Vec2, vel: Vec2, mass: f32) -> Entity {
        app.world_mut()
            .spawn((
                Sprite::default(),
                Block {
                    mass,
                    angular_velocity: 0.0,
                    inertia: 0.0,
                    fcoeff: 0.25,
                    playerNum: 1,
                    rotated: false,
                },
                Velocity(vel),
                AngularVelocity(0.0),
                Transform::from_xyz(pos.x, pos.y, 1.0),
            ))
            .id()
    }

    fn run_physics(app: &mut App, secs: f32) {
        let mut schedule = Schedule::default();
        schedule.add_systems(simulate);
        for _ in 0..(secs / DT) as u32 {
            app.world_mut()
                .resource_mut::<Time>()
                .advance_by(Duration::from_secs_f32(DT));
            schedule.run(app.world_mut());
        }
    }

    fn vx(app: &App, e: Entity) -> f32 {
        app.world().get::<Velocity>(e).unwrap().x
    }

    fn at(app: &App, e: Entity) -> Vec3 {
        app.world().get::<Transform>(e).unwrap().translation
    }

    #[test]
    fn gusts_last_five_seconds_and_start_about_every_thirty() {
        let mut wind = Wind::default();
        let (mut starts, mut lengths) = (Vec::new(), Vec::new());
        let (mut seen_left, mut seen_right) = (false, false);
        for step in 0..(64 * 60 * 60) {
            let now = step as f32 * DT;
            let before = wind.direction();
            wind.tick(DT);
            match (before, wind.direction()) {
                (0, d) if d != 0 => {
                    starts.push(now);
                    seen_left |= d < 0;
                    seen_right |= d > 0;
                }
                (b, 0) if b != 0 => lengths.push(now - starts.last().unwrap()),
                _ => {}
            }
        }
        assert!((9.9..15.1).contains(&starts[0]), "first at {}", starts[0]);
        assert!(starts.len() > 100, "{} gusts in an hour", starts.len());
        assert!(seen_left && seen_right);
        assert!(lengths.iter().all(|l| (l - GUST_SECS).abs() < 0.1));
        for pair in starts.windows(2) {
            let gap = pair[1] - pair[0];
            assert!((24.9..35.1).contains(&gap), "gap of {gap}");
        }
    }

    #[test]
    fn wind_pushes_airborne_bodies_by_mass() {
        for direction in [-1i8, 0, 1] {
            let mut app = physics_app(blowing(direction));
            let light = body(&mut app, Vec2::new(0.0, 300.0), Vec2::ZERO, 1.0);
            let heavy = body(&mut app, Vec2::new(300.0, 300.0), Vec2::ZERO, 1.5);
            run_physics(&mut app, 1.0);
            let expected = direction as f32 * WIND_FORCE;
            assert!((vx(&app, light) - expected).abs() < 0.5);
            assert!((vx(&app, heavy) - expected / 1.5).abs() < 0.5);
        }
    }

    #[test]
    fn headwind_slows_a_bullet_bill_without_turning_it_around() {
        let mut app = physics_app(blowing(-1));
        let bill = body(&mut app, Vec2::new(-300.0, 0.0), Vec2::new(200.0, 0.0), 1.0);
        app.world_mut().entity_mut(bill).insert(BulletBill);
        run_physics(&mut app, GUST_SECS);
        // Contacts slower than physics::BOUNCE_MIN_SPEED (60) don't set the bullet bill off
        let speed = vx(&app, bill);
        assert!((60.0..190.0).contains(&speed), "speed {speed}");
    }

    #[test]
    fn held_block_is_sheltered() {
        let mut app = physics_app(blowing(1));
        let held = body(&mut app, Vec2::new(0.0, 275.0), Vec2::ZERO, 1.0);
        app.world_mut().entity_mut(held).insert(BeingPlaced);
        run_physics(&mut app, 1.0);
        assert_eq!(at(&app, held), Vec3::new(0.0, 275.0, 1.0));
    }

    // How far the top block ends up from where it started, after settling and then a whole gust
    fn tower_drift(direction: i8, offset: impl Fn(usize) -> f32, blocks: usize) -> Vec3 {
        let mut app = physics_app(blowing(0));
        let x = Side::Left.base_center();
        let tower: Vec<Entity> = (0..blocks)
            .map(|i| {
                let pos = Vec2::new(x + offset(i), BASE_Y + 12.0 + 24.0 * i as f32);
                body(&mut app, pos, Vec2::ZERO, 1.0)
            })
            .collect();
        run_physics(&mut app, 2.0);
        let top = *tower.last().unwrap();
        let start = at(&app, top);
        app.insert_resource(blowing(direction));
        run_physics(&mut app, GUST_SECS);
        at(&app, top) - start
    }

    #[test]
    fn well_built_tower_survives_a_gust() {
        for direction in [-1i8, 1] {
            let drift = tower_drift(direction, |_| 0.0, 10);
            println!("straight tower, wind {direction}: {drift}");
            assert!(drift.x.abs() < 5.0 && drift.y.abs() < 3.0, "{drift}");
        }
    }

    #[test]
    fn barely_balanced_block_is_blown_over() {
        // Nearly half of the top block hangs over the edge of the one below
        let overhang = |i: usize| if i == 1 { 47.5 } else { 0.0 };
        let calm = tower_drift(0, overhang, 2);
        let blown = tower_drift(1, overhang, 2);
        println!("overhang: calm {calm}, blown {blown}");
        assert!(calm.y.abs() < 3.0, "fell without wind: {calm}");
        assert!(blown.y < -3.0, "wind didn't tip it: {blown}");
    }

    #[test]
    fn wind_messages_round_trip() {
        for direction in [-1, 0, 1] {
            assert_eq!(
                parse_wind(wind_message(direction).as_bytes()),
                Some(direction)
            );
        }
        // Key echoes and junk aren't wind
        for junk in [&b"W"[..], b"W,", b"W,7", b"W,x", b"$,1,100"] {
            assert_eq!(parse_wind(junk), None);
        }
    }
}
