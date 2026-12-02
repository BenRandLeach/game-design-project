use crate::{GameState, server};

use crate::game::BlockId;
use crate::server::{IsHost, server_listener};
use crate::physics::ExplosionAnimation;
use crate::side::Side;
use bevy::input::keyboard;
use bevy::prelude::*;
use bevy::{color::palettes::css::DARK_BLUE, window::WindowEvent::PanGesture};
use std::{
    io::ErrorKind,
    net::{SocketAddr, UdpSocket},
};

#[derive(Resource, Default)]
pub struct ServerInput {
    pub input: u8,
}

#[derive(Resource, Default)]
pub struct Client1Money {
    pub money: u64,
}

#[derive(Resource, Default)]
pub struct Client2Money {
    pub money: u64,
}
#[derive(Resource, Default)]
pub struct MyPlayer(pub u8);
#[derive(Component)]
pub struct MyHeldBlock{
    pub bank: bool,
}
#[derive(Resource)]
pub struct PredictionOn(pub bool);

#[derive(Resource, Default)]
pub struct PendRotat{
    pub target: Option<Quat>,
    pub since: f32, //rollback
}

const MOVE_SPEED: f32 = 5.0;
const SETTLE_SECS: f32 = 0.15;
const SNAP_DIST: f32 = 80.0; //a gap bigger that this is a mistake
const SYNC_RATE: f32 = 0.2;
const ROTAT_CONF_SECS : f32 = 0.3;

#[derive(Resource, Default)]
pub struct LastMoveTime(pub f32);

impl ClientSocket {
    pub fn send(&self, bytes: &[u8]) -> std::io::Result<usize> {
        self.socket.send_to(bytes, self.serv_addy)
    }
}
pub struct ClientPlugin;
impl Plugin for ClientPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(GameState::Game), network_ui)
            .add_systems(
                OnEnter(GameState::Game),
                start_connect
                    .after(network_ui)
                    .run_if(resource_exists::<ClientSocket>),
            )
            .add_systems(
                // Not FixedUpdate: a frame can run 0 or 2 ticks, which drops or doubles key presses
                Update,
                do_send_button.run_if(resource_exists::<ClientSocket>),
            )
            .add_systems(
                Update, 
                crate::physics::animate_explosions
            )
            .add_systems(
                FixedUpdate,
                // After the server, so the host gets its own echo on the same tick
                client_listener
                    .after(server_listener)
                    .run_if(resource_exists::<ClientSocket>),
            )
            .init_resource::<MyPlayer>()
            .insert_resource(PredictionOn(true))
            .add_systems(Update, toggle_pred)
            .add_systems(FixedUpdate, predict_block.after(client_listener).run_if(resource_exists::<ClientSocket>.and_then(not(resource_exists::<IsHost>)),
        ))
            .init_resource::<PendRotat>()
            .add_systems(Update, predict_rotation.run_if(resource_exists::<ClientSocket>.and_then(not(resource_exists::<IsHost>))
            ),)
            .init_resource::<LastMoveTime>()
            .add_systems(FixedUpdate, send_move_keys.run_if(resource_exists::<ClientSocket>))
            .add_systems(
                FixedUpdate,
                despawn_stale_copies.after(client_listener).run_if(
                    resource_exists::<ClientSocket>.and_then(not(resource_exists::<IsHost>)),
                ),
            );
    }
}

#[derive(Component)]
struct MoneyText(u8);

// When the server last sent this copy's position; copies it stops sending get removed
#[derive(Component)]
pub struct LastSeen(f32);

// The server stops sending entities it despawned, so drop copies it hasn't mentioned for a while
const STALE_AFTER_SECS: f32 = 0.5;

fn despawn_stale_copies(
    mut commands: Commands,
    time: Res<Time>,
    copies: Query<(Entity, &LastSeen)>,
) {
    let now = time.elapsed_secs();
    for (entity, seen) in &copies {
        if now - seen.0 > STALE_AFTER_SECS {
            commands.entity(entity).despawn();
        }
    }
}

#[derive(Resource)]
pub struct ClientSocket {
    socket: UdpSocket,
    serv_addy: SocketAddr,
}
#[derive(Component)]
pub struct statusText;

#[derive(Component)]
pub struct SendButton;

pub fn stop_server_input(mut input: ResMut<ServerInput>) {
    input.input = b'0';
}

pub fn connect(commands: &mut Commands, text: &str) -> String {
    let full = if text.contains(':') {
        text.to_string()
    } else {
        format!("{text}:7777")
    };
    let Ok(serv_addy) = full.parse::<SocketAddr>() else {
        return format!("'{text}' is not a valid IP");
    };
    let socket = match UdpSocket::bind("0.0.0.0:0") {
        Ok(s) => s,
        Err(e) => return format!("couldnt open socket: {e}"),
    };
    socket.set_nonblocking(true).ok();
    commands.insert_resource(ClientSocket { socket, serv_addy });

    // Every copy grabs port 7777 at startup and calls itself host. If the typed IP
    // isn't this computer, we're joining someone else, so stop being a host;
    // otherwise the block positions the real host sends get ignored.
    // Binding to an IP only works if it belongs to this machine.
    let ip_is_mine = serv_addy.ip().is_loopback()
        || UdpSocket::bind(SocketAddr::new(serv_addy.ip(), 0)).is_ok();
    if !ip_is_mine {
        commands.remove_resource::<crate::server::ServerSocket>();
        commands.remove_resource::<IsHost>();
        println!("joining {serv_addy}, not the host");
    }

    format!("Ready to talk to {serv_addy}")
}
//draws the send button and status line
fn network_ui(
    mut commands: Commands,
    client: Option<Res<ClientSocket>>,
    mut p1: ResMut<Client1Money>,
    mut p2: ResMut<Client2Money>,
) {
    *&mut p1.money = 100;
    *&mut p2.money = 100;
    let status_mess = match &client {
        Some(c) => format!("connected to {}", c.serv_addy),
        None => String::from("not connected"),
    };
    let parent = commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                top: px(10),
                left: px(10),
                flex_direction: FlexDirection::Column,
                row_gap: px(8),
                ..default()
            },
            DespawnOnExit(GameState::Game),
        ))
        .id();
    let send_button = commands
        .spawn((Button, SendButton, BackgroundColor(DARK_BLUE.into())))
        .id();
    //let send_label = commands.spawn(Text::new("Send")).id();
    let status = commands.spawn((Text::new(status_mess), statusText)).id();
}
fn start_connect(
    client: Option<Res<ClientSocket>>,
    mut status: Single<&mut Text, With<statusText>>,
) {
    status.0 = match &client {
        Some(c) => match c.socket.send_to(b"Q", c.serv_addy) {
            Ok(n) => format!("sent {n} bytes"),
            Err(e) => format!("failure to send : {e}"),
        },
        None => String::from("Not connected, enter IP on the start screen"),
    };
    status.0 = match &client {
        Some(c) => match c.socket.send_to(b"Q", c.serv_addy) {
            Ok(n) => format!("sent {n} bytes"),
            Err(e) => format!("failure to send : {e}"),
        },
        None => String::from("Not connected, enter IP on the start screen"),
    };
}
fn do_send_button(
    keyboard_input: Res<ButtonInput<KeyCode>>,
    client: Option<Res<ClientSocket>>,
    mut status: Single<&mut Text, With<statusText>>,
) {
    if keyboard_input.just_pressed(KeyCode::KeyB) {
        status.0 = match &client {
            Some(c) => match c.socket.send_to(b"B", c.serv_addy) {
                Ok(n) => format!("sent {n} bytes"),
                Err(e) => format!("failure to send : {e}"),
            },
            None => String::from("Not connected, enter IP on the start screen"),
        };
    } else if keyboard_input.just_pressed(KeyCode::KeyG) {
        status.0 = match &client {
            Some(c) => match c.socket.send_to(b"G", c.serv_addy) {
                Ok(n) => format!("sent {n} bytes"),
                Err(e) => format!("failure to send : {e}"),
            },
            None => String::from("Not connected, enter IP on the start screen"),
        };
    } else if keyboard_input.pressed(KeyCode::KeyS) {
        status.0 = match &client {
            Some(c) => match c.socket.send_to(b"S", c.serv_addy) {
                Ok(n) => format!("sent {n} bytes"),
                Err(e) => format!("failure to send : {e}"),
            },
            None => String::from("Not connected, enter IP on the start screen"),
        };
    } else if keyboard_input.pressed(KeyCode::KeyT) {
        status.0 = match &client {
            Some(c) => match c.socket.send_to(b"T", c.serv_addy) {
                Ok(n) => format!("sent {n} bytes"),
                Err(e) => format!("failure to send : {e}"),
            },
            None => String::from("Not connected, enter IP on the start screen"),
        };
    }
    else if keyboard_input.pressed(KeyCode::KeyY) {
        status.0 = match &client {
            Some(c) => match c.socket.send_to(b"Y", c.serv_addy) {
                Ok(n) => format!("sent {n} bytes"),
                Err(e) => format!("failure to send : {e}"),
            },
            None => String::from("Not connected, enter IP on the start screen"),
        };
    }
    else if keyboard_input.just_pressed(KeyCode::KeyR) {
        status.0 = match &client {
            Some(c) => match c.socket.send_to(b"R", c.serv_addy) {
                Ok(n) => format!("sent {n} bytes"),
                Err(e) => format!("failure to send : {e}"),
            },
            None => String::from("Not connected, enter IP on the start screen"),
        };
    
    } else if keyboard_input.just_pressed(KeyCode::KeyI) {
        status.0 = match &client {
            Some(c) => match c.socket.send_to(b"I", c.serv_addy) {
                Ok(n) => format!("sent {n} bytes"),
                Err(e) => format!("failure to send : {e}"),
            },
            None => String::from("Not connected, enter IP on the start screen"),
        };
    } else if keyboard_input.just_pressed(KeyCode::KeyJ) {
        status.0 = match &client {
            Some(c) => match c.socket.send_to(b"J", c.serv_addy) {
                Ok(n) => format!("sent {n} bytes"),
                Err(e) => format!("failure to send : {e}"),
            },
            None => String::from("Not connected, enter IP on the start screen"),
        };
    } else if keyboard_input.just_pressed(KeyCode::KeyL) {
        status.0 = match &client {
            Some(c) => match c.socket.send_to(b"L", c.serv_addy) {
                Ok(n) => format!("sent {n} bytes"),
                Err(e) => format!("failure to send : {e}"),
            },
            None => String::from("Not connected, enter IP on the start screen"),
        };
    } else if keyboard_input.just_pressed(KeyCode::KeyM) {
        status.0 = match &client {
            Some(c) => match c.socket.send_to(b"M", c.serv_addy) {
                Ok(n) => format!("sent {n} bytes"),
                Err(e) => format!("failure to send : {e}"),
            },
            None => String::from("Not connected, enter IP on the start screen"),
        };
    } else if keyboard_input.just_pressed(KeyCode::KeyN) {
        status.0 = match &client {
            Some(c) => match c.socket.send_to(b"N", c.serv_addy) {
                Ok(n) => format!("sent {n} bytes"),
                Err(e) => format!("failure to send : {e}"),
            },
            None => String::from("Not connected, enter IP on the start screen"),
        };
    } else if keyboard_input.just_pressed(KeyCode::KeyO) {
        status.0 = match &client {
            Some(c) => match c.socket.send_to(b"O", c.serv_addy) {
                Ok(n) => format!("sent {n} bytes"),
                Err(e) => format!("failure to send : {e}"),
            },
            None => String::from("Not connected, enter IP on the start screen"),
        }; 
    }
}

pub fn client_listener(
    mut commands: Commands,
    mut client: ResMut<ClientSocket>,
    mut status: Query<&mut Text, With<statusText>>,
    mut input: ResMut<ServerInput>,
    asset_server: Res<AssetServer>,
    mut me: ResMut<MyPlayer>,
    prediction: Res<PredictionOn>,
    mut pending: ResMut<PendRotat>,
    last_move: Res<LastMoveTime>,
    mut blocks: Query<(
    Entity,
    &BlockId,
    &mut Transform,
    &mut Sprite,
    Option<&mut LastSeen>,
    Has<ExplosionAnimation>,
    )>,
    mut p1: ResMut<Client1Money>,
    mut p2: ResMut<Client2Money>,
    mut wind: ResMut<crate::wind::ClientWind>,
    is_host: Option<Res<IsHost>>,
    time: Res<Time>,
) {
    let mut buf = [0u8; 1024];
    let mut spawned_this_call: Vec<u32> = Vec::new();

    loop {
        match client.socket.recv_from(&mut buf) {
            Ok((n, from)) => {
                if n == 0 {
                    continue;
                }
                let first_byte = buf[0];
                if first_byte == b'$' {
                    let text = String::from_utf8_lossy(&buf[..n]);
                    let mut parts = text.split(',');
                    let (Some(moneySign_s), Some(playerNum_s), Some(moneyAmount_s)) =
                        (parts.next(), parts.next(), parts.next())
                    else {
                        continue;
                    };
                    let (Ok(moneySign), Ok(playerNum), Ok(moneyAmount)) = (
                        moneySign_s.trim().parse::<char>(),
                        playerNum_s.trim().parse::<u32>(),
                        moneyAmount_s.trim().parse::<u64>(),
                    ) else {
                        continue;
                    };
                    if playerNum == 1 {
                        *&mut p1.money = moneyAmount;
                    } else {
                        *&mut p2.money = moneyAmount;
                    }
                }else if first_byte == b'P' {
                    let text = String::from_utf8_lossy(&buf[..n]);
                    if let Some(num) = text.split(',').nth(1).and_then(|s| s.trim().parse::<u8>().ok()){
                        me.0 = num;
                        println!("i am player {num}");
                    }
                }else if let Some(direction) = crate::wind::parse_wind(&buf[..n]) {
                    wind.0 = direction;
                }else if first_byte.is_ascii_digit() {
                    // On the host, these entities are the server's real bodies: never overwrite them
                    if is_host.is_some() {
                        continue;
                    }
                    let text = String::from_utf8_lossy(&buf[..n]);
                    let mut parts = text.split(',');

                    let (Some(id_s), Some(x_s), Some(y_s), Some(rot_s)) =
                        (parts.next(), parts.next(), parts.next(), parts.next())
                    else { continue; };

                    let kind = parts.next()
                        .and_then(|k| k.trim().parse::<u8>().ok())
                        .unwrap_or(0);

                    let exploded = parts.next()
                        .and_then(|e| e.trim().parse::<u8>().ok())
                        .unwrap_or(0) == 1;
                    let held = parts.next().map_or(false, |s| s.trim() == "1");
                    let owner = parts.next().and_then(|s| s.trim().parse::<u8>().ok()).unwrap_or(0);
                    let mine_and_held = held && owner == me.0;
                    let (Ok(id), Ok(x), Ok(y), Ok(rot)) = (
                        id_s.trim().parse::<u32>(),
                        x_s.trim().parse::<f32>(),
                        y_s.trim().parse::<f32>(),
                        rot_s.trim().parse::<f32>(),
                    ) else {
                        continue;
                    };
                    
                    // Optional 5th field: 0 wood, 1 bank, 2 cannon, 3 cannonball
                    /*let kind = parts
                        .next()
                        .and_then(|k| k.trim().parse::<u8>().ok())
                        .unwrap_or(0);*/
                    //print!("{}",kind);
                    let now = time.elapsed_secs();

                    let mut found = false;

                    for (entity, bid, mut transform, mut sprite, seen, has_animation) in &mut blocks {
                        if bid.0 == id {
                           if mine_and_held && prediction.0{
                            let gap = x -transform.translation.x;
                            let settled = now - last_move.0 > SETTLE_SECS;

                            if gap.abs() > SNAP_DIST{
                                transform.translation.x = x;
                                println!("rollback: snapped{:.1}px to server x {:.1}", gap, x);

                            }else if settled && gap.abs() > 0.01{
                                let step = gap * SYNC_RATE;
                                    if step.abs() < 0.5{
                                        transform.translation.x = x;
                                }else{transform.translation.x += step; }
                                println!("syncing to server: off by {:.1}px", gap);
                            }

                           }else{
                            transform.translation.x = x;
                           }
                            transform.translation.y = y;
                           // transform.rotation = Quat::from_rotation_z(rot);
                           let server_rot = Quat::from_rotation_z(rot);
                           match pending.target{
                            Some(target) if mine_and_held && prediction.0 => {
                                if server_rot.angle_between(target) < 0.05{
                                    pending.target = None;
                                    transform.rotation = server_rot;
                                    println!("rotation confirmed by server");
                                }else if now - pending.since > ROTAT_CONF_SECS{
                                    pending.target = None;
                                    transform.rotation = server_rot;
                                    println!("rollback:server rejected rotation, undoing");
                                }

                            }
                            _=> transform.rotation = server_rot,
                           }

                            if mine_and_held{
                                commands.entity(entity).insert(MyHeldBlock {bank: kind == 1});

                            }else{
                                commands.entity(entity).remove::<MyHeldBlock>();
                            }

                            if let Some(mut seen) = seen {
                                seen.0 = now;
                            }

                            if exploded && !has_animation {
                                sprite.image = asset_server.load("MPExplosion1.png");

                                commands.entity(entity).insert(ExplosionAnimation {
                                    timer: Timer::from_seconds(0.1, TimerMode::Repeating),
                                    frame: 0,
                                });
                            }

                            found = true;
                            break;
                        }
                    }

                    if !found && !spawned_this_call.contains(&id) {
                        let (image, custom_size) = match kind {
                            1 => (
                                "Bank_Block.png",
                                Some(crate::physics::block_half_size(true) * 2.0),
                            ),
                            2 => ("MPCannon.png", None),
                            3 => ("cannonball2.png", Some(crate::game::CANNONBALL_SPRITE_SIZE)),
                            4 => ("StoneBlock.png",None),
                            5 => ("MPBulletBill.png", None),
                            6 => ("slingshot.png", None),
                            _ => ("MPWoodB.png", None),
                        };
                        commands.spawn((
                            Sprite {
                                image: asset_server.load(image),
                                custom_size,
                                ..default()
                            },
                            BlockId(id),
                            LastSeen(now),
                            Transform::from_xyz(x, y, 1.0)
                                .with_rotation(Quat::from_rotation_z(rot)),
                        ));
                        spawned_this_call.push(id);
                    }
                } else if is_host.is_none() {
                    // The host acts only on ClientInput, which knows who pressed the key
                    input.input = first_byte;
                }
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => break,
            Err(e) => {
                println!("recv error: {e}");
                break;
            }
        }
    }
}

fn toggle_pred(keyboard: Res<ButtonInput<KeyCode>>, mut prediction: ResMut<PredictionOn>){
    if keyboard.just_pressed(KeyCode::KeyP){

        prediction.0 = !prediction.0;
        println!("client side pred: {}", if prediction.0 {"On"} else {"Off"});
    }
}

fn predict_block(keyboard: Res<ButtonInput<KeyCode>>, prediction: Res<PredictionOn>, me: Res<MyPlayer>, mut my_block: Query<(&mut Transform, &MyHeldBlock)>, time:Res<Time>, mut last_move: ResMut<LastMoveTime>,){
    if !prediction.0{
        return;
    }
    let Some(side) = Side::for_player(me.0) else{ return; };
    let Ok((mut transform, held)) = my_block.single_mut() else{
        return;
    };
    let dir = if keyboard.pressed(KeyCode::KeyS) || keyboard.pressed(KeyCode::KeyT) || keyboard.pressed(KeyCode::KeyY){
        0.
    }
    else if keyboard.pressed(KeyCode::KeyA){
        -1. 
    }
    else if keyboard.pressed(KeyCode::KeyD){
        1. 
    }
    else{
        0.
    };
    transform.translation.x += dir * MOVE_SPEED;
    if dir!= 0.{
        last_move.0 = time.elapsed_secs();
    }

    let half = crate::physics::block_half_size(held.bank);
    let angle = transform.rotation.to_euler(EulerRot::XYZ).2;
    let  rotated = (angle.abs() - std::f32::consts::FRAC_PI_2).abs()< 0.1;
    let half_width = if rotated {half.y} else{half.x};
    let min_x = side.base_left() + half_width;
    let max_x = side.base_right() - half_width;
    transform.translation.x = transform.translation.x.clamp(min_x, max_x)
}

fn is_sideways(rotation: Quat)-> bool{
    let angle = rotation.to_euler(EulerRot::XYZ).2;
    (angle.abs() - std::f32::consts::FRAC_PI_2).abs()<0.1
}
fn predict_rotation(keyboard: Res<ButtonInput<KeyCode>>, prediction: Res<PredictionOn>, me: Res<MyPlayer>, time: Res<Time>, mut pending: ResMut<PendRotat>, mut my_block: Query<(&mut Transform, &MyHeldBlock)>){
    if !prediction.0 {
        pending.target = None;
        return ;
    }
    let Ok((mut transform, held)) = my_block.single_mut() else{
        pending.target = None;
        return;
    };
    let Some(side) = Side::for_player(me.0) else{
        return;
    };
    let r_was_sent = keyboard.just_pressed(KeyCode::KeyR)
    && !keyboard.just_pressed(KeyCode::KeyB)
    && !keyboard.just_pressed(KeyCode::KeyG)
    && !keyboard.pressed(KeyCode::KeyS)
    && !keyboard.pressed(KeyCode::KeyT)
    && !keyboard.pressed(KeyCode::KeyY);
    if !r_was_sent{
        return;
    }
    let curr = pending.target.unwrap_or(transform.rotation);

    let half = crate::physics::block_half_size(held.bank);
    let new_half_w = if is_sideways(curr) {half.x} else{half.y};
    let x = transform.translation.x;
if x< side.base_left() + new_half_w || x > side.base_right() - new_half_w {return;}

let target = curr * Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
transform.rotation = target;
pending.target = Some(target);
pending.since = time.elapsed_secs();
println!("predicted rotation waitign for server");
}
fn send_move_keys(keyboard: Res<ButtonInput<KeyCode>>, client: Res<ClientSocket>){
    if keyboard.pressed(KeyCode::KeyS)||keyboard.pressed(KeyCode::KeyT) || keyboard.pressed(KeyCode::KeyY){
        return;
    }
    let key: &[u8] = if keyboard.pressed(KeyCode::KeyA){
        b"A"
    }else if keyboard.pressed(KeyCode::KeyD){
        b"D"
    }else{
        return;
    };
    let _ = client.send(key);
}