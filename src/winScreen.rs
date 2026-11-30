use bevy::prelude::*;
use crate::{GameState, PROGRESS_FRAME, PROGRESS_HEIGHT, PROGRESS_LENGTH};
const SLIDE_SIZE: Vec2 = Vec2::new(1280.0, 720.0);
use crate::client::Client1Money;
use crate::client::Client2Money;
#[derive(Component)]
struct playerOneWin;
#[derive(Message, Default)]
pub struct WinScreen;
#[derive(Component)]
struct playerTwoWin;

pub struct WinScreenPlugin;
impl Plugin for WinScreenPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, load_win)
            .add_systems(OnEnter(GameState::WinScreen), setup_win)
            .add_message::<WinScreen>();
    }
}

fn load_win(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    //mut loading_assets: ResMut<LoadingAssets>,
) {

}

fn setup_win(mut commands: Commands, asset_server: Res<AssetServer>,p1: Res<Client1Money>,
    p2: Res<Client2Money>,) {

    if p1.money>p2.money{
    commands.spawn((
        Sprite 
                        {image: asset_server.load("Player1Wins.png"), ..default()},
        Transform::from_xyz(0., 0., 0.7),

    ));}
    else{
    commands.spawn((
        Sprite 
                        {image: asset_server.load("Player2Wins.png"), ..default()},
        Transform::from_xyz(0., 0., 0.7),

    ));
    }
}