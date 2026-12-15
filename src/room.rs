/*
Multiplayer rooms: games that several humans play together online, with CPU
players filling the empty seats.

A game joins by implementing RoomGame and being listed in ROOM_GAMES. Clients
(e.g. the parlor-tricks NIF) then drive every listed game the same way through
RoomEngine, passing the game state around as an opaque JSON string, so they
never need to know a game's rules or types.
*/

use std::marker::PhantomData;

use serde::{de::DeserializeOwned, Serialize};

use crate::games::cat_in_the_box::CatInTheBox;
use crate::games::cincosverdes::CincosVerdesGame;
use crate::games::dealers_dilemma;
use crate::games::hearts::HeartsGame;
use crate::games::hotdog::HotdogGame;
use crate::games::kaibosh::KaiboshGame;
use crate::games::kansascity::KansasCityGame;
use crate::games::northwood::Northwood;
use crate::games::otter1p::OtterGame;
use crate::games::pala::PalaGame;
use crate::games::smm::SMMGame;
use crate::games::so8::SixOfVIIIGame;
use crate::games::stickem::StickEmGame;
use crate::games::szs;
use crate::games::threetrickypigs::ThreeTrickyPigsGame;
use crate::games::torchlit::TorchlitGame;
use crate::games::trickorbid::TrickOrBidGame;
use crate::games::yokai2p::Yokai2pGame;

// Every game that can be played in a room, in the order clients should list them
// (alphabetical by name)
pub static ROOM_GAMES: &[&dyn RoomEngine] = &[
    &Engine::<ThreeTrickyPigsGame>(PhantomData),
    &Engine::<CatInTheBox>(PhantomData),
    &Engine::<CincosVerdesGame>(PhantomData),
    &Engine::<dealers_dilemma::Game>(PhantomData),
    &Engine::<Northwood>(PhantomData),
    &Engine::<HeartsGame>(PhantomData),
    &Engine::<HotdogGame>(PhantomData),
    &Engine::<KaiboshGame>(PhantomData),
    &Engine::<KansasCityGame>(PhantomData),
    &Engine::<OtterGame>(PhantomData),
    &Engine::<PalaGame>(PhantomData),
    &Engine::<szs::Game>(PhantomData),
    &Engine::<SixOfVIIIGame>(PhantomData),
    &Engine::<SMMGame>(PhantomData),
    &Engine::<StickEmGame>(PhantomData),
    &Engine::<TorchlitGame>(PhantomData),
    &Engine::<TrickOrBidGame>(PhantomData),
    &Engine::<Yokai2pGame>(PhantomData),
];

pub fn room_game(id: &str) -> Option<&'static dyn RoomEngine> {
    ROOM_GAMES.iter().copied().find(|g| g.id() == id)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomStatus {
    pub current_player: usize,
    pub game_over: bool,
    pub current_is_human: bool,
    // Tricks completed so far this game, so clients can pause after each one
    pub trick_count: usize,
}

// A game-independent summary of what one player sees, enough for a plain board
// that can play any room game. Added to every view under "table".
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Table {
    pub current_player: usize,
    pub game_over: bool,
    // Seats that won (several for a team, none when a solo game is lost)
    pub winners: Vec<usize>,
    // What the player should do now, or what is going on
    pub prompt: String,
    pub hand: Vec<TableCard>,
    // The card each seat has played to the current trick
    pub trick: Vec<Option<TableCard>>,
    // The last completed trick, so players can see how it ended
    pub last_trick: Option<LastTrick>,
    // One score per seat (partners show their team's score)
    pub scores: Vec<i32>,
    // Empty unless this player can move now
    pub legal_moves: Vec<TableMove>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TableCard {
    pub id: i32,
    // Short name, e.g. "Q♠" or "Goblin 3"
    pub label: String,
    pub suit: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LastTrick {
    // By seat
    pub cards: Vec<Option<TableCard>>,
    pub winner: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TableMove {
    pub action: i32,
    pub label: String,
}

impl TableMove {
    pub fn new(action: i32, label: impl Into<String>) -> Self {
        TableMove {
            action,
            label: label.into(),
        }
    }

    // Labels a move that plays (or picks) one of the given cards
    pub fn card(action: i32, cards: &[TableCard]) -> Self {
        let label = cards
            .iter()
            .find(|c| c.id == action)
            .map(|c| c.label.clone())
            .unwrap_or_else(|| format!("Move {}", action));
        TableMove { action, label }
    }
}

// What a game provides to be played in a room
pub trait RoomGame: Serialize + DeserializeOwned + 'static {
    // Stable identifier used by clients (e.g. in URLs and saved rooms)
    const ID: &'static str;
    const NAME: &'static str;
    // Supported player counts, smallest first. A single seat is always human.
    const PLAYER_COUNTS: &'static [usize];

    type View: Serialize;

    // New game; num_players and the seats are already validated
    fn new_room(num_players: usize, human_players: Vec<usize>) -> Self;
    fn num_players(&self) -> usize;
    fn room_status(&self) -> RoomStatus;
    // Everything one player may see, with hidden information removed
    fn player_view(&self, player: usize) -> Self::View;
    fn table(&self, player: usize) -> Table;
    // Validated move for untrusted input
    fn try_room_move(&mut self, player: usize, action: i32) -> Result<(), String>;
    // ISMCTS move for the current player; the game is not over
    fn ai_move(&self, iterations: usize, threads: usize) -> i32;
}

// RoomGame over JSON state, usable without knowing the game's type
pub trait RoomEngine: Sync {
    fn id(&self) -> &'static str;
    fn name(&self) -> &'static str;
    fn player_counts(&self) -> &'static [usize];
    fn new_game(&self, num_players: usize, human_players: Vec<usize>) -> Result<String, String>;
    fn status(&self, state: &str) -> Result<RoomStatus, String>;
    // JSON of the game's own view with the Table added under "table"
    fn view(&self, state: &str, player: usize) -> Result<String, String>;
    fn apply_move(&self, state: &str, player: usize, action: i32) -> Result<String, String>;
    fn ai_move(&self, state: &str, iterations: usize, threads: usize) -> Result<i32, String>;
}

struct Engine<G>(PhantomData<fn() -> G>);

impl<G: RoomGame> Engine<G> {
    fn load(state: &str) -> Result<G, String> {
        serde_json::from_str(state).map_err(|e| format!("invalid state: {}", e))
    }

    fn load_for(state: &str, player: usize) -> Result<G, String> {
        let game = Self::load(state)?;
        if player >= game.num_players() {
            return Err(format!("invalid seat: {}", player));
        }
        Ok(game)
    }
}

fn dump<T: Serialize>(value: &T) -> Result<String, String> {
    serde_json::to_string(value).map_err(|e| e.to_string())
}

impl<G: RoomGame> RoomEngine for Engine<G> {
    fn id(&self) -> &'static str {
        G::ID
    }

    fn name(&self) -> &'static str {
        G::NAME
    }

    fn player_counts(&self) -> &'static [usize] {
        G::PLAYER_COUNTS
    }

    fn new_game(&self, num_players: usize, human_players: Vec<usize>) -> Result<String, String> {
        if !G::PLAYER_COUNTS.contains(&num_players) {
            return Err(format!(
                "{} can't be played with {} players",
                G::NAME,
                num_players
            ));
        }
        if let Some(p) = human_players.iter().find(|p| **p >= num_players) {
            return Err(format!("invalid seat: {}", p));
        }
        dump(&G::new_room(num_players, human_players))
    }

    fn status(&self, state: &str) -> Result<RoomStatus, String> {
        Ok(Self::load(state)?.room_status())
    }

    fn view(&self, state: &str, player: usize) -> Result<String, String> {
        let game = Self::load_for(state, player)?;
        let mut view = serde_json::to_value(game.player_view(player)).map_err(|e| e.to_string())?;
        let table = serde_json::to_value(game.table(player)).map_err(|e| e.to_string())?;
        match view.as_object_mut() {
            Some(fields) => {
                fields.insert("table".to_string(), table);
            }
            None => return Err("a player view must be a JSON object".to_string()),
        }
        dump(&view)
    }

    fn apply_move(&self, state: &str, player: usize, action: i32) -> Result<String, String> {
        let mut game = Self::load_for(state, player)?;
        game.try_room_move(player, action)?;
        dump(&game)
    }

    fn ai_move(&self, state: &str, iterations: usize, threads: usize) -> Result<i32, String> {
        let game = Self::load(state)?;
        if game.room_status().game_over {
            return Err("game is over".to_string());
        }
        let threads = threads.clamp(1, iterations.max(1));
        Ok(game.ai_move(iterations.max(threads), threads))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_unique_and_player_counts_sorted() {
        for (i, game) in ROOM_GAMES.iter().enumerate() {
            assert!(ROOM_GAMES[..i].iter().all(|g| g.id() != game.id()));
            assert!(!game.player_counts().is_empty());
            assert!(game.player_counts().windows(2).all(|w| w[0] < w[1]));
        }
    }

    #[test]
    fn rejects_bad_player_counts_and_seats() {
        let hearts = room_game("hearts").unwrap();
        assert!(hearts.new_game(5, vec![0]).is_err());
        assert!(hearts.new_game(3, vec![3]).is_err());
        let state = hearts.new_game(3, vec![0]).unwrap();
        assert!(hearts.view(&state, 3).is_err());
        assert!(hearts.apply_move(&state, 3, 0).is_err());
        assert!(room_game("nope").is_none());
    }

    // Every listed game can be played to the end through RoomEngine alone,
    // always taking the first legal move from the table
    #[test]
    fn every_game_plays_to_the_end_through_the_table() {
        for game in ROOM_GAMES {
            for &num_players in game.player_counts() {
                let humans: Vec<usize> = (0..num_players).collect();
                let mut state = game.new_game(num_players, humans).unwrap();
                let mut moves = 0;
                loop {
                    let status = game.status(&state).unwrap();
                    if status.game_over {
                        break;
                    }
                    let mut moved = false;
                    for player in 0..num_players {
                        let view: serde_json::Value =
                            serde_json::from_str(&game.view(&state, player).unwrap()).unwrap();
                        let table = &view["table"];
                        assert_eq!(table["scores"].as_array().unwrap().len(), num_players);
                        assert_eq!(table["trick"].as_array().unwrap().len(), num_players);
                        let legal = table["legalMoves"].as_array().unwrap();
                        // Confirm a selection rather than undo it, so the game moves on
                        let choice = legal
                            .iter()
                            .find(|m| m["action"].as_i64().unwrap() != -3)
                            .or(legal.first());
                        if let Some(m) = choice {
                            assert!(!m["label"].as_str().unwrap().starts_with("Move "));
                            let action = m["action"].as_i64().unwrap() as i32;
                            state = game.apply_move(&state, player, action).unwrap();
                            moved = true;
                            break;
                        }
                    }
                    assert!(moved, "{}: nobody can move", game.id());
                    moves += 1;
                    assert!(moves < 20_000, "{}: game doesn't end", game.id());
                }
            }
        }
    }

    // Random legal moves reach more of each game's paths than always taking the first
    #[test]
    fn every_game_plays_to_the_end_with_random_moves() {
        use rand::seq::SliceRandom;
        let mut rng = rand::thread_rng();
        for game in ROOM_GAMES {
            for &num_players in game.player_counts() {
                for _ in 0..5 {
                    let humans: Vec<usize> = (0..num_players).collect();
                    let mut state = game.new_game(num_players, humans).unwrap();
                    let mut moves = 0;
                    while !game.status(&state).unwrap().game_over {
                        let options: Vec<(usize, i32)> = (0..num_players)
                            .flat_map(|player| {
                                let view: serde_json::Value =
                                    serde_json::from_str(&game.view(&state, player).unwrap())
                                        .unwrap();
                                view["table"]["legalMoves"]
                                    .as_array()
                                    .unwrap()
                                    .iter()
                                    .map(|m| (player, m["action"].as_i64().unwrap() as i32))
                                    .collect::<Vec<_>>()
                            })
                            .collect();
                        let (player, action) = *options
                            .choose(&mut rng)
                            .unwrap_or_else(|| panic!("{}: nobody can move", game.id()));
                        state = game.apply_move(&state, player, action).unwrap();
                        moves += 1;
                        assert!(moves < 50_000, "{}: game doesn't end", game.id());
                    }
                }
            }
        }
    }

    // Collects every JSON object in a value, nested ones included
    fn objects(value: &serde_json::Value, found: &mut Vec<serde_json::Value>) {
        match value {
            serde_json::Value::Object(fields) => {
                found.push(value.clone());
                fields.values().for_each(|v| objects(v, found));
            }
            serde_json::Value::Array(items) => items.iter().for_each(|v| objects(v, found)),
            _ => {}
        }
    }

    // Right after the deal (before anyone passes cards), no player's view
    // holds a card from another player's hand
    #[test]
    fn views_hide_other_players_hands() {
        for game in ROOM_GAMES {
            for &num_players in game.player_counts() {
                if num_players == 1 {
                    continue;
                }
                for _ in 0..5 {
                    let state = game
                        .new_game(num_players, (0..num_players).collect())
                        .unwrap();
                    let views: Vec<serde_json::Value> = (0..num_players)
                        .map(|p| serde_json::from_str(&game.view(&state, p).unwrap()).unwrap())
                        .collect();
                    for (p, view) in views.iter().enumerate() {
                        let mut seen = vec![];
                        objects(view, &mut seen);
                        for (q, other) in views.iter().enumerate() {
                            if p == q {
                                continue;
                            }
                            let hand = other["hand"]
                                .as_array()
                                .unwrap_or_else(|| panic!("{}: views need a hand", game.id()));
                            assert!(!hand.is_empty(), "{}", game.id());
                            for card in hand {
                                assert!(
                                    !seen.contains(card),
                                    "{}: player {} sees {} from player {}'s hand",
                                    game.id(),
                                    p,
                                    card,
                                    q
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn moves_out_of_turn_are_rejected() {
        for game in ROOM_GAMES {
            let num_players = *game.player_counts().last().unwrap();
            if num_players == 1 {
                continue;
            }
            let state = game
                .new_game(num_players, (0..num_players).collect())
                .unwrap();
            let current = game.status(&state).unwrap().current_player;
            let view: serde_json::Value =
                serde_json::from_str(&game.view(&state, current).unwrap()).unwrap();
            let action = view["table"]["legalMoves"][0]["action"].as_i64().unwrap() as i32;
            let other = (current + 1) % num_players;
            let other_view: serde_json::Value =
                serde_json::from_str(&game.view(&state, other).unwrap()).unwrap();
            // Hearts lets everyone pass at once; otherwise only the current player moves
            if other_view["table"]["legalMoves"]
                .as_array()
                .unwrap()
                .is_empty()
            {
                assert!(
                    game.apply_move(&state, other, action).is_err(),
                    "{}",
                    game.id()
                );
            }
        }
    }

    #[test]
    fn ai_moves_are_legal() {
        for game in ROOM_GAMES {
            let num_players = *game.player_counts().last().unwrap();
            let state = game.new_game(num_players, vec![]).unwrap();
            let status = game.status(&state).unwrap();
            let action = game.ai_move(&state, 50, 2).unwrap();
            assert!(game
                .apply_move(&state, status.current_player, action)
                .is_ok());
        }
    }
}
