/*
Game: Torchlit
Designer: David Spalinski
BoardGameGeek: https://boardgamegeek.com/boardgame/433205/torchlit
*/

use core::panic;
use std::{
    cmp::Ordering,
    collections::{HashMap, HashSet},
};

use enum_iterator::{all, Sequence};
use ismcts::IsmctsHandler;
use rand::thread_rng;
use rand::{seq::SliceRandom, Rng};
use serde::{Deserialize, Serialize};

use crate::room::{LastTrick, RoomGame, RoomStatus, Table, TableCard, TableMove};
use crate::utils::shuffle_and_divide_matching_cards;

// Used to indicate when a player does not want to spawn more monsters
pub const CONFIRM_SPAWN: i32 = -2;
pub const UNDO_SPAWN: i32 = -3;
// Max points
// 2 - 1 point for each card of that number (6 suits)
// 2 points for a dragon (one of each number)
// 6 2 points for each opponent torch
// 3 points for lighting one's own torch
const MAX_POINTS_PER_HAND: f64 = 13.0;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum State {
    #[default]
    // Select a card from hand as torch
    LightTorch,
    // Trick play
    Play,
    // Select cards in the current trick to play on dungeons
    SpawnMonsters,
}

#[derive(
    Debug,
    Clone,
    Default,
    Serialize,
    Sequence,
    Deserialize,
    PartialEq,
    Eq,
    Copy,
    Hash,
    PartialOrd,
    Ord,
)]
#[serde(rename_all = "camelCase")]
pub enum Suit {
    #[default]
    Goblin = 0,
    Ghost = 1,
    Mimic = 2,
    Beholder = 3,
    Skull = 4,
    Dragon = 5,
    Ooze = 6,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum Location {
    #[default]
    Deck,
    Hand,
    Play,
    TricksTaken,
    Dungeon,
    Score,
    ReorderHand,
    Message,
    CardsBurned,
    Torch,
    // Cards which will be played to the dungeon
    WardenStaged,
    // Cards which will not be played to the dungeon
    WardenRemoved,
    // Cards that have been put in a dungeon
    DungeonMonsters,
    // Cards that are being scored
    ScoredCards,
    // Show torches that have been dropped
    DroppedTorch,
    // Show torches that are lit
    LitTorch,
    // Underneath player score
    RevealTorch,
    // Middle of the screen
    RevealMonster,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct Card {
    id: i32,
    pub suit: Suit,
    value: i32,
    dropped_torch: bool,
}

impl Card {
    pub fn get_points(&self) -> i32 {
        if self.dropped_torch || self.suit == Suit::Dragon {
            2
        } else {
            1
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, Hash, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ChangeType {
    #[default]
    Deal,
    Play,
    TricksToWinner,
    TricksToDungeon,
    Faceup,
    Shuffle,
    Score,
    ShowPlayable,
    HidePlayable,
    OptionalPause,
    ShowWinningCards,
    GameOver,
    Reorder,
    PassCard,
    Message,
    // Move undealt cards off the table
    CardsBurned,
    LightTorch,
    MoveAdventurer,
    // Show torches that have been dropped
    DroppedTorch,
    // Show torches that are lit
    LitTorch,
    // Initially reveal a player's torch card
    RevealTorch,
    // Zoom in on dungeon cards in the middle of the screen as they are scored
    RevealMonster,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    #[serde(rename(serialize = "type", deserialize = "type"))]
    pub change_type: ChangeType,
    object_id: i32,
    dest: Location,
    start_score: i32,
    end_score: i32,
    offset: usize,
    player: usize,
    length: usize,
    highlight: bool,
    message: Option<String>,
    dropped_torch: bool,
    dismiss_after_seconds: i32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerView {
    pub player: usize,
    pub state: State,
    pub current_player: usize,
    pub lead_player: usize,
    pub dealer: usize,
    pub round: usize,
    pub scores: [i32; 4],
    pub winner: Option<usize>,
    // Only this player's hand is visible
    pub hand: Vec<Card>,
    pub hand_sizes: [usize; 4],
    // Only this player's torch is visible
    pub torch: Option<Card>,
    pub has_torch: [bool; 4],
    pub current_trick: [Option<Card>; 4],
    pub voids: [Vec<Suit>; 4],
    pub dungeon_cards: [Vec<Card>; 8],
    pub player_dungeon_offset: [i32; 4],
    pub spawnable_cards: Vec<Card>,
    pub spawnable_staged: Vec<Card>,
    // Empty unless it is this player's turn
    pub legal_moves: Vec<i32>,
    // Suit that must be followed in the current trick (None if nothing led or a dragon was led)
    pub lead_suit: Option<Suit>,
    // Who is winning the trick on the table so far (or won it, while the warden spawns)
    pub trick_status: Option<TrickOutcome>,
    // The last trick that was cleared from the table, with the monsters spawned from it
    pub last_trick: Option<TrickOutcome>,
    // How the previous hand was scored
    pub last_hand: Option<HandResult>,
    // Points each dungeon is currently worth
    pub dungeon_points: [i32; 8],
    // Tricks cleared from the table so far this game
    pub trick_count: usize,
}

// Outcome of a (possibly partial) trick
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TrickOutcome {
    pub cards: [Option<Card>; 4],
    pub lead_player: usize,
    // Player holding the strongest card (dragons beat the led suit, which beats other suits)
    pub winning_player: usize,
    pub winning_value: i32,
    // Every player who played the winning value advances one dungeon
    pub movers: Vec<usize>,
    // The player who played the lowest value (the last one in turn order on a tie)
    pub dungeon_warden: usize,
    // Monsters the warden put into the dungeons (only once the trick is cleared)
    pub spawned: Vec<Card>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct HandResult {
    pub round: usize,
    // The card each player ended the hand with as their torch
    pub torches: [Card; 4],
    // A torch stays lit when its value matches the player's dungeon; otherwise it is dropped there
    pub torch_lit: [bool; 4],
    // Dungeon each player ended the hand in
    pub dungeons: [i32; 4],
    // Points scored this hand (dungeon share + 3 for a lit torch)
    pub points: [i32; 4],
}

#[derive(Debug, Clone, PartialEq)]
pub struct TrickResult {
    pub dungeon_warden: usize,
    pub movers: Vec<usize>,
    pub winning_value: i32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TorchlitGame {
    // Current game state
    pub state: State,
    // Which player is making a move now
    pub current_player: usize, // 0 - 2
    // Player who led the current trick
    pub lead_player: usize,
    // Cards each player has played in the current trick
    pub current_trick: [Option<Card>; 4],
    // Cards in each player's hand
    pub hands: [Vec<Card>; 4],
    // Voids revealed when a player couldn't follow a lead card (used during determination)
    pub voids: [Vec<Suit>; 4],
    // Player who starts the next hand
    pub dealer: usize,
    // List of list of animations to run after a move is made to get from the current state to the next state
    pub changes: Vec<Vec<Change>>,
    // When running simulations we save time by not creating vecs and structs to be added to the change animation list
    pub no_changes: bool,
    // Current score of the game (per team)
    pub scores: [i32; 4],
    // Game winner
    pub winner: Option<usize>,
    // Use experimental reward function for comparison
    pub experiment: bool,
    // Current round
    pub round: usize,
    // Which player is the human player
    pub human_player: Option<usize>,
    // Additional human players for multiplayer games (e.g. several humans online with CPUs filling the rest)
    #[serde(default)]
    pub human_players: Vec<usize>,
    // Cards selected as the torch card
    pub torches: [Option<Card>; 4],
    // Cards at each dungeon space
    pub dungeon_cards: [Vec<Card>; 8],
    // Dungeon card player is on
    pub player_dungeon_offset: [i32; 4],
    // Cards that have not been selected to be spawned - initially set to the trick
    pub spawnable_cards: Vec<Card>,
    // Cards that have been staged to be spawned
    pub spawnable_staged: Vec<Card>,
    // Result of the full trick on the table while the warden spawns monsters
    #[serde(default)]
    pub completed_trick: Option<TrickOutcome>,
    // Last trick cleared from the table this hand
    #[serde(default)]
    pub last_trick: Option<TrickOutcome>,
    #[serde(default)]
    pub last_hand: Option<HandResult>,
    #[serde(default)]
    pub trick_count: usize,
}

impl TorchlitGame {
    pub fn new() -> Self {
        let mut game = Self {
            no_changes: false,
            ..Default::default()
        };
        let mut rng = rand::thread_rng();
        game.dealer = rng.gen_range(0..4);
        game.deal();
        game
    }

    pub fn new_with_human_player(human_player: usize) -> Self {
        let mut game = Self {
            no_changes: false,
            ..Default::default()
        };
        let mut rng = rand::thread_rng();
        game.dealer = rng.gen_range(0..4);
        game.human_player = Some(human_player);
        game.deal();
        game
    }

    // Multiplayer game where any number of seats are human and the rest are CPU players
    pub fn new_with_human_players(human_players: Vec<usize>) -> Self {
        let mut game = Self {
            no_changes: false,
            human_players,
            ..Default::default()
        };
        let mut rng = rand::thread_rng();
        game.dealer = rng.gen_range(0..4);
        game.deal();
        game
    }

    pub fn is_human(&self, player: usize) -> bool {
        self.human_player == Some(player) || self.human_players.contains(&player)
    }

    // Called at the start of a game and when a new hand is dealt
    pub fn deal(&mut self) {
        self.state = State::LightTorch;
        self.round += 1;
        self.hands = [vec![], vec![], vec![], vec![]];
        self.player_dungeon_offset = [0; 4];
        self.torches = [None; 4];
        self.current_player = self.dealer;
        self.lead_player = self.current_player;
        self.current_trick = [None; 4];
        self.dealer = (self.dealer + 1) % 4;
        self.voids = [vec![], vec![], vec![], vec![]];
        self.dungeon_cards = [
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
            vec![],
        ];
        self.spawnable_cards = vec![];
        self.spawnable_staged = vec![];
        self.completed_trick = None;
        self.last_trick = None;
        let mut cards = TorchlitGame::deck();
        let shuffle_index = self.new_change();
        let deal_index = self.new_change();
        self.add_change(
            shuffle_index,
            Change {
                change_type: ChangeType::Shuffle,
                object_id: 0,
                dest: Location::Deck,
                ..Default::default()
            },
        );
        self.add_change(
            shuffle_index,
            Change {
                change_type: ChangeType::Message,
                message: Some("".to_string()),
                ..Default::default()
            },
        );
        for player in 0..4 {
            self.add_change(
                shuffle_index,
                Change {
                    change_type: ChangeType::MoveAdventurer,
                    player,
                    offset: 0,
                    dest: Location::Dungeon,
                    ..Default::default()
                },
            );
        }
        for hand_index in 0..14 {
            for player in 0..4 {
                let card = cards.pop().unwrap();
                self.add_change(
                    deal_index,
                    Change {
                        change_type: ChangeType::Deal,
                        object_id: card.id,
                        dest: Location::Hand,
                        player,
                        offset: hand_index,
                        length: 14,
                        ..Default::default()
                    },
                );
                self.hands[player].push(card);
            }
        }
        for player in 0..4 {
            self.sort_hand(player);
            self.reorder_hand(player, player == 0);
        }
        self.show_playable();
        self.show_message();
    }

    pub fn deck() -> Vec<Card> {
        let mut deck = Vec::new();
        let mut id = 0;

        for suit in all::<Suit>() {
            for value in 0..=7 {
                deck.push(Card {
                    id,
                    value,
                    suit,
                    dropped_torch: false,
                });
                id += 1;
            }
        }

        deck.shuffle(&mut thread_rng());

        deck
    }

    pub fn get_moves(self: &TorchlitGame) -> Vec<i32> {
        match self.state {
            State::LightTorch => self.playable_card_ids(),
            State::Play => self.playable_card_ids(),
            State::SpawnMonsters => self.spawn_actions(),
        }
    }

    pub fn current_player_card_ids(&self) -> Vec<i32> {
        self.hands[self.current_player]
            .iter()
            .map(|c| c.id)
            .collect()
    }

    pub fn get_lead_suit(&self) -> Option<Suit> {
        self.current_trick[self.lead_player].map(|card| card.suit)
    }

    pub fn playable_card_ids(&self) -> Vec<i32> {
        if self.torches[self.current_player].is_none() {
            // Any card can be played on the last trick when the torch card
            // is placed back in the players' hands (may follow)
            return self.current_player_card_ids();
        }
        let lead_suit = self.get_lead_suit();
        // Must follow except when a dragon is led
        if lead_suit.is_some() && lead_suit != Some(Suit::Dragon) {
            let moves: Vec<i32> = self.hands[self.current_player]
                .iter()
                .filter(|c| Some(c.suit) == lead_suit)
                .map(|c| c.id)
                .collect();
            if !moves.is_empty() {
                return moves;
            }
        }
        self.current_player_card_ids()
    }

    pub fn spawn_actions(&self) -> Vec<i32> {
        let mut playable_actions: Vec<i32> = self.spawnable_cards.iter().map(|c| c.id).collect();
        let trick_suits: HashSet<Suit> = self
            .current_trick
            .iter()
            .flatten()
            .map(|c| c.suit)
            .collect();

        if trick_suits.len() == 4 || playable_actions.is_empty() {
            playable_actions.push(CONFIRM_SPAWN);
        }

        if self.is_human(self.current_player) && !self.spawnable_staged.is_empty() {
            playable_actions.push(UNDO_SPAWN);
        }

        playable_actions
    }

    fn pop_card(&mut self, id: i32) -> Card {
        let pos = self.hands[self.current_player]
            .iter()
            .position(|c| c.id == id)
            .unwrap();

        self.hands[self.current_player].remove(pos)
    }

    fn apply_move_internal(&mut self, action: i32) {
        match self.state {
            State::LightTorch => {
                let card = self.pop_card(action);
                self.torches[self.current_player] = Some(card);
                let change_index = self.new_change();
                self.add_change(
                    change_index,
                    Change {
                        change_type: ChangeType::LightTorch,
                        object_id: action,
                        dest: Location::Torch,
                        player: self.current_player,
                        ..Default::default()
                    },
                );
                if self.current_player == 0 {
                    self.reorder_hand(0, false);
                }
                self.current_player = (self.current_player + 1) % 4;
                if self.torches[self.current_player].is_some() {
                    // When everyone has played a torch begin the trick taking phase
                    self.state = State::Play;
                }
            }
            State::Play => {
                let card = self.pop_card(action);
                let lead_suit = self.get_lead_suit();
                self.add_change(
                    0,
                    Change {
                        change_type: ChangeType::Play,
                        object_id: action,
                        dest: Location::Play,
                        player: self.current_player,
                        ..Default::default()
                    },
                );

                self.reorder_hand(self.current_player, false);

                self.current_trick[self.current_player] = Some(card);

                // Dragons do not need to be followed
                if let Some(suit) = lead_suit {
                    if lead_suit != Some(Suit::Dragon)
                        && Some(card.suit) != lead_suit
                        && !self.voids[self.current_player].contains(&suit)
                    {
                        // Player has revealed a void
                        self.voids[self.current_player].push(suit);
                    }
                }

                self.current_player = (self.current_player + 1) % 4;
                self.hide_playable();

                if self.current_trick.iter().flatten().count() == 4 {
                    // End trick

                    if self.hands.iter().map(|h| h.len()).all(|l| l == 1) {
                        // When there is only one card left in each player's hand each player's torch
                        // card is moved back into their hand
                        for (player, torch) in self.torches.iter_mut().enumerate() {
                            if let Some(torch) = torch.take() {
                                self.hands[player].push(torch);
                            }
                        }
                        self.reorder_hand(0, false);
                    }

                    let trick_result = self.get_trick_result();
                    self.completed_trick = self.trick_outcome();
                    let movers = trick_result.movers;
                    let index = self.new_change();
                    for trick_winner in &movers {
                        self.add_change(
                            index,
                            Change {
                                change_type: ChangeType::ShowWinningCards,
                                object_id: self.current_trick[*trick_winner].unwrap().id,
                                dest: Location::Play,
                                ..Default::default()
                            },
                        );
                    }
                    for trick_winner in &movers {
                        let index = self.new_change();
                        self.player_dungeon_offset[*trick_winner] =
                            (self.player_dungeon_offset[*trick_winner] + 1) % 8;
                        self.add_change(
                            index,
                            Change {
                                change_type: ChangeType::MoveAdventurer,
                                player: *trick_winner,
                                offset: self.player_dungeon_offset[*trick_winner] as usize,
                                highlight: true,
                                dest: Location::Dungeon,
                                ..Default::default()
                            },
                        );
                    }

                    self.add_change(
                        index,
                        Change {
                            change_type: ChangeType::Message,
                            message: Some(format!(
                                "All players that played {} advance",
                                trick_result.winning_value
                            )),
                            ..Default::default()
                        },
                    );

                    let index = self.new_change();
                    self.add_change(
                        index,
                        Change {
                            change_type: ChangeType::OptionalPause,
                            object_id: 0,
                            dest: Location::Play,
                            ..Default::default()
                        },
                    );

                    let index = self.new_change();
                    self.add_change(
                        index,
                        Change {
                            change_type: ChangeType::Message,
                            ..Default::default()
                        },
                    );
                    // Remove highlight from adventurers
                    for trick_winner in &movers {
                        self.add_change(
                            index,
                            Change {
                                change_type: ChangeType::MoveAdventurer,
                                player: *trick_winner,
                                offset: self.player_dungeon_offset[*trick_winner] as usize,
                                highlight: false,
                                dest: Location::Dungeon,
                                ..Default::default()
                            },
                        );
                    }

                    self.current_player = trick_result.dungeon_warden;
                    self.lead_player = self.current_player;

                    self.state = State::SpawnMonsters;
                    self.reset_spawn();
                }
            }
            State::SpawnMonsters => {
                if action == CONFIRM_SPAWN {
                    let index = self.new_change();
                    if !self.is_human(self.current_player) {
                        let player_name = self.player_name_string(self.current_player);
                        let message = format!("{} selected which monsters to spawn", player_name,);
                        self.set_message(Some(message), index);
                        self.add_change(
                            index,
                            Change {
                                change_type: ChangeType::OptionalPause,
                                ..Default::default()
                            },
                        );
                    }
                    for card in self.spawnable_staged.clone().iter() {
                        self.dungeon_cards[card.value as usize].push(*card);
                        let height = self.dungeon_cards[card.value as usize].len() - 1;
                        self.add_change(
                            index,
                            Change {
                                change_type: ChangeType::TricksToDungeon,
                                object_id: card.id,
                                offset: card.value as usize,
                                length: height,
                                dest: Location::DungeonMonsters,
                                ..Default::default()
                            },
                        );
                    }

                    self.end_trick();

                    return;
                }
                if action == UNDO_SPAWN {
                    self.reset_spawn();
                    return;
                }
                let pos = self
                    .spawnable_cards
                    .iter()
                    .position(|c| c.id == action)
                    .unwrap();
                let card = self.spawnable_cards.remove(pos);
                let index = self.new_change();
                let mut height = self.dungeon_cards[card.value as usize].len();
                // Remove all cards that share the suit of the staged card from spawnable cards
                for c in self.spawnable_staged.clone().iter() {
                    if c.value == card.value {
                        height += 1;
                    }
                    if c.suit == card.suit {
                        self.add_change(
                            index,
                            Change {
                                change_type: ChangeType::Play,
                                object_id: card.id,
                                dest: Location::WardenRemoved,
                                ..Default::default()
                            },
                        );
                    }
                }
                self.spawnable_cards.retain(|c| c.suit != card.suit);
                self.spawnable_staged.push(card);
                self.add_change(
                    index,
                    Change {
                        change_type: ChangeType::Play,
                        object_id: card.id,
                        dest: Location::DungeonMonsters,
                        offset: card.value as usize,
                        highlight: true,
                        length: height,
                        ..Default::default()
                    },
                );
            }
        }
    }

    pub fn reset_spawn(&mut self) {
        self.spawnable_staged = vec![];
        self.spawnable_cards = self.current_trick.iter().flatten().cloned().collect();
        let index = self.new_change();
        for (player, card) in self.current_trick.clone().iter().flatten().enumerate() {
            self.add_change(
                index,
                Change {
                    object_id: card.id,
                    change_type: ChangeType::Play,
                    dest: Location::Play,
                    player,
                    ..Default::default()
                },
            );
        }
        self.show_playable();
    }

    pub fn end_trick(&mut self) {
        self.state = State::Play;
        self.current_player = self.lead_player;

        // Animate spawned cards from the staging area to the dungeons
        let change_index = self.new_change();

        for card in self.current_trick {
            if self.spawnable_staged.contains(&card.unwrap()) {
                continue;
            }
            self.add_change(
                change_index,
                Change {
                    change_type: ChangeType::CardsBurned,
                    object_id: card.unwrap().id,
                    dest: Location::CardsBurned,
                    ..Default::default()
                },
            );
        }

        // Clear trick
        self.last_trick = self.completed_trick.take().map(|outcome| TrickOutcome {
            spawned: self.spawnable_staged.clone(),
            ..outcome
        });
        self.trick_count += 1;
        self.current_trick = [None; 4];
        self.spawnable_staged = vec![];
        self.spawnable_cards = vec![];

        if self.hands.iter().all(|h| h.len() == 1) {
            // Score the hand

            self.hide_playable();
            let scores_before = self.scores;
            let dungeons = self.player_dungeon_offset;

            let mut torch_points = [0; 4];
            let mut players_per_space: HashMap<i32, i32> = HashMap::new();

            let index = self.new_change();

            for (player, torch_point) in torch_points.iter_mut().enumerate() {
                let mut torch_card = *self.hands[player].first().unwrap();
                if torch_card.value == self.player_dungeon_offset[player] {
                    *torch_point = 3;
                } else {
                    torch_card.dropped_torch = true;
                    self.dungeon_cards[torch_card.value as usize].push(torch_card);
                }
                self.hands[player] = vec![torch_card];
                *players_per_space
                    .entry(self.player_dungeon_offset[player])
                    .or_insert(0) += 1;
                self.add_change(
                    index,
                    Change {
                        change_type: ChangeType::RevealTorch,
                        dest: Location::RevealTorch,
                        object_id: torch_card.id,
                        player,
                        ..Default::default()
                    },
                );
            }

            self.add_change(
                index,
                Change {
                    change_type: ChangeType::Message,
                    message: Some("Torches have been revealed".to_string()),
                    ..Default::default()
                },
            );

            self.add_change(
                index,
                Change {
                    change_type: ChangeType::OptionalPause,
                    ..Default::default()
                },
            );

            let mut dropped_torch: bool = false;

            // Flip over the dropped torches
            for player in 0..4 {
                let torch_card = self.hands[player].first().unwrap();
                if !torch_card.dropped_torch {
                    continue;
                }
                dropped_torch = true;
                self.add_change(
                    index,
                    Change {
                        change_type: ChangeType::RevealTorch,
                        dest: Location::RevealTorch,
                        object_id: torch_card.id,
                        dropped_torch: true,
                        player,
                        ..Default::default()
                    },
                );
            }

            self.add_change(
                index,
                Change {
                    change_type: ChangeType::OptionalPause,
                    dismiss_after_seconds: 2,
                    ..Default::default()
                },
            );

            if dropped_torch {
                self.add_change(
                    index,
                    Change {
                        change_type: ChangeType::Message,
                        message: Some("Dropped torches are added to dungeons".to_string()),
                        ..Default::default()
                    },
                );
                // Animate dropped torches to dungeons
                for dungeon in 0..=7 {
                    let dungeon_cards = self.dungeon_cards[dungeon as usize].clone();
                    for (offset, card) in dungeon_cards.iter().enumerate() {
                        if !card.dropped_torch {
                            continue;
                        }
                        self.add_change(
                            index,
                            Change {
                                change_type: ChangeType::TricksToDungeon,
                                object_id: card.id,
                                dest: Location::DungeonMonsters,
                                offset: card.value as usize,
                                length: offset,
                                dropped_torch: card.dropped_torch,
                                ..Default::default()
                            },
                        );
                    }
                }
            }

            for dungeon in 0..=7 {
                let total_players_at_space = players_per_space.get(&dungeon).unwrap_or(&0);
                if *total_players_at_space == 0 {
                    continue;
                }
                let dungeon_cards = self.dungeon_cards[dungeon as usize].clone();
                let dungeon_points = dungeon_cards.iter().map(|c| c.get_points()).sum::<i32>();
                let per_player_points = dungeon_points / total_players_at_space;
                let index = self.new_change();
                for (offset, card) in dungeon_cards.iter().enumerate() {
                    self.add_change(
                        index,
                        Change {
                            change_type: ChangeType::RevealMonster,
                            object_id: card.id,
                            dest: Location::RevealMonster,
                            dropped_torch: card.dropped_torch,
                            offset,
                            length: self.dungeon_cards[dungeon as usize].len(),
                            ..Default::default()
                        },
                    );
                }
                for player in 0..4 {
                    if self.player_dungeon_offset[player] != dungeon {
                        continue;
                    }
                    self.add_change(
                        index,
                        Change {
                            change_type: ChangeType::Message,
                            object_id: 0,
                            dest: Location::Message,
                            message: Some(self.score_message(player, per_player_points, dungeon)),
                            ..Default::default()
                        },
                    );
                    self.add_change(
                        index,
                        Change {
                            change_type: ChangeType::MoveAdventurer,
                            player,
                            offset: dungeon as usize,
                            highlight: true,
                            dest: Location::Dungeon,
                            ..Default::default()
                        },
                    );
                    self.add_change(
                        index,
                        Change {
                            change_type: ChangeType::Score,
                            object_id: 0,
                            dest: Location::Score,
                            player,
                            start_score: self.scores[player],
                            end_score: self.scores[player] + per_player_points,
                            ..Default::default()
                        },
                    );
                    self.scores[player] += per_player_points;
                    self.add_change(
                        index,
                        Change {
                            change_type: ChangeType::OptionalPause,
                            ..Default::default()
                        },
                    );
                    self.add_change(
                        index,
                        Change {
                            change_type: ChangeType::MoveAdventurer,
                            player,
                            offset: self.player_dungeon_offset[player] as usize,
                            highlight: false,
                            dest: Location::Dungeon,
                            ..Default::default()
                        },
                    );
                }
                for card in dungeon_cards.iter() {
                    self.add_change(
                        index,
                        Change {
                            change_type: ChangeType::CardsBurned,
                            object_id: card.id,
                            dest: Location::CardsBurned,
                            ..Default::default()
                        },
                    );
                }
            }

            // Show torch points
            for (player, &torch_point) in torch_points.iter().enumerate() {
                if torch_point == 0 {
                    continue;
                }
                let index = self.new_change();
                let torch_message = self.torch_message(player);
                self.add_change(
                    index,
                    Change {
                        change_type: ChangeType::LitTorch,
                        object_id: self.hands[player].first().unwrap().id,
                        dest: Location::LitTorch,
                        ..Default::default()
                    },
                );
                self.add_change(
                    index,
                    Change {
                        change_type: ChangeType::Message,
                        message: Some(torch_message),
                        ..Default::default()
                    },
                );
                self.add_change(
                    index,
                    Change {
                        change_type: ChangeType::Score,
                        object_id: 0,
                        dest: Location::Score,
                        player,
                        start_score: self.scores[player],
                        end_score: self.scores[player] + torch_points[player],
                        ..Default::default()
                    },
                );
                self.scores[player] += torch_points[player];
                self.add_change(
                    index,
                    Change {
                        change_type: ChangeType::OptionalPause,
                        ..Default::default()
                    },
                );
                self.add_change(
                    index,
                    Change {
                        change_type: ChangeType::CardsBurned,
                        object_id: self.hands[player].first().unwrap().id,
                        dest: Location::CardsBurned,
                        ..Default::default()
                    },
                );
            }

            let torches = [0, 1, 2, 3].map(|p| *self.hands[p].first().unwrap());
            self.last_hand = Some(HandResult {
                round: self.round,
                torches,
                torch_lit: torches.map(|c| !c.dropped_torch),
                dungeons,
                points: [0, 1, 2, 3].map(|p| self.scores[p] - scores_before[p]),
            });

            if self.round >= 3 {
                // The game is over
                let max_score = self.scores.iter().max().unwrap();
                // FIXME: implement tiebreaker
                // Tiebreaker
                // If there is a tie, the player who scored the most
                // points in the last round wins
                // If a tie persists, the victory is shared
                self.winner = Some(self.scores.iter().position(|&x| x == *max_score).unwrap());
                let change_index = self.new_change();
                self.add_change(
                    change_index,
                    Change {
                        change_type: ChangeType::GameOver,
                        object_id: 0,
                        dest: Location::Deck,
                        ..Default::default()
                    },
                );
                return;
            }
            self.deal();
        }
    }

    pub fn apply_move(&mut self, action: i32) {
        self.changes = vec![vec![]]; // card from player to table
        if !self.get_moves().contains(&action) {
            println!("Invalid move: {}", action);
            println!("Moves: {:?}", self.get_moves());
            panic!("Invalid move");
        }
        self.apply_move_internal(action);
        self.show_playable();
        self.show_message();
    }

    // Validated version of apply_move for untrusted input (e.g. from a network client)
    pub fn try_apply_move(&mut self, player: usize, action: i32) -> Result<(), String> {
        if self.winner.is_some() {
            return Err("game is over".to_string());
        }
        if player != self.current_player {
            return Err(format!("it is not player {}'s turn", player));
        }
        if !self.get_moves().contains(&action) {
            return Err(format!("invalid move: {}", action));
        }
        self.apply_move(action);
        Ok(())
    }

    // State as seen by a single player, with other players' hands and torches hidden
    pub fn view_for(&self, player: usize) -> PlayerView {
        let mut hand = self.hands[player].clone();
        hand.sort_by(human_card_sorter);
        PlayerView {
            player,
            state: self.state.clone(),
            current_player: self.current_player,
            lead_player: self.lead_player,
            dealer: self.dealer,
            round: self.round,
            scores: self.scores,
            winner: self.winner,
            hand,
            hand_sizes: [0, 1, 2, 3].map(|p| self.hands[p].len()),
            torch: self.torches[player],
            has_torch: [0, 1, 2, 3].map(|p| self.torches[p].is_some()),
            current_trick: self.current_trick,
            voids: self.voids.clone(),
            dungeon_cards: self.dungeon_cards.clone(),
            player_dungeon_offset: self.player_dungeon_offset,
            spawnable_cards: self.spawnable_cards.clone(),
            spawnable_staged: self.spawnable_staged.clone(),
            legal_moves: if self.winner.is_none() && self.current_player == player {
                self.get_moves()
            } else {
                vec![]
            },
            lead_suit: match self.state {
                State::Play => self.get_lead_suit().filter(|s| *s != Suit::Dragon),
                _ => None,
            },
            trick_status: match self.state {
                State::SpawnMonsters => self.completed_trick.clone(),
                _ => self.trick_outcome(),
            },
            last_trick: self.last_trick.clone(),
            last_hand: self.last_hand.clone(),
            dungeon_points: [0, 1, 2, 3, 4, 5, 6, 7]
                .map(|d| self.dungeon_cards[d].iter().map(|c| c.get_points()).sum()),
            trick_count: self.trick_count,
        }
    }

    // Who is winning the trick on the table so far, following the same rules as get_trick_result.
    // Only meaningful while the trick is being played (the lead player changes once it is complete).
    pub fn trick_outcome(&self) -> Option<TrickOutcome> {
        self.get_lead_suit()?;
        let played: Vec<(usize, Card)> = (0..4)
            .map(|offset| (self.lead_player + offset) % 4)
            .filter_map(|p| self.current_trick[p].map(|c| (p, c)))
            .collect();
        let (winning_player, winning_card) = *played
            .iter()
            .max_by_key(|(_, c)| self.value_for_card(c))
            .unwrap();
        let lowest_value = played.iter().map(|(_, c)| c.value).min().unwrap();
        Some(TrickOutcome {
            cards: self.current_trick,
            lead_player: self.lead_player,
            winning_player,
            winning_value: winning_card.value,
            movers: played
                .iter()
                .filter(|(_, c)| c.value == winning_card.value)
                .map(|(p, _)| *p)
                .collect(),
            dungeon_warden: played
                .iter()
                .filter(|(_, c)| c.value == lowest_value)
                .last()
                .unwrap()
                .0,
            spawned: vec![],
        })
    }

    #[inline]
    fn new_change(&mut self) -> usize {
        self.changes.push(vec![]);
        self.changes.len() - 1
    }

    #[inline]
    fn add_change(&mut self, index: usize, change: Change) {
        if self.no_changes {
            return;
        }
        self.changes[index].push(change);
    }

    #[inline]
    pub fn sort_hand(&mut self, player: usize) {
        if player != 0 {
            return;
        }
        self.hands[player].sort_by(human_card_sorter);
    }

    #[inline]
    pub fn reorder_hand(&mut self, player: usize, force_new_animation: bool) {
        if self.no_changes {
            return;
        }
        if self.changes.is_empty() || force_new_animation {
            self.new_change();
        }
        let length = self.hands[player].len();
        let index = self.changes.len() - 1;
        self.changes[index].extend(self.hands[player].iter().enumerate().map(|(offset, card)| {
            Change {
                change_type: ChangeType::Reorder,
                dest: Location::ReorderHand,
                object_id: card.id,
                player,
                offset,
                length,
                ..Default::default()
            }
        }));
    }

    fn show_playable(&mut self) {
        if self.changes.is_empty() {
            self.changes = vec![vec![]];
        }
        let change_index = self.new_change();
        self.add_change(
            change_index,
            Change {
                object_id: CONFIRM_SPAWN,
                change_type: ChangeType::HidePlayable,
                dest: Location::Hand,
                player: self.current_player,
                ..Default::default()
            },
        );
        self.add_change(
            change_index,
            Change {
                object_id: UNDO_SPAWN,
                change_type: ChangeType::HidePlayable,
                dest: Location::Hand,
                player: self.current_player,
                ..Default::default()
            },
        );
        if self.human_player.is_some() && self.current_player == self.human_player.unwrap() {
            if self.state == State::SpawnMonsters {
                for card in self.current_trick.clone().iter().flatten() {
                    self.add_change(
                        change_index,
                        Change {
                            object_id: card.id,
                            change_type: ChangeType::HidePlayable,
                            dest: Location::Hand,
                            player: self.current_player,
                            ..Default::default()
                        },
                    );
                }
                for card in self.spawnable_staged.clone().iter() {
                    self.add_change(
                        change_index,
                        Change {
                            object_id: card.id,
                            change_type: ChangeType::ShowPlayable,
                            dest: Location::Hand,
                            player: self.current_player,
                            ..Default::default()
                        },
                    );
                }
            }
            let moves = self.get_moves();
            for id in moves {
                self.add_change(
                    change_index,
                    Change {
                        object_id: id,
                        change_type: ChangeType::ShowPlayable,
                        dest: Location::Hand,
                        player: self.current_player,
                        ..Default::default()
                    },
                );
            }
        } else {
            self.hide_playable();
        }
    }

    fn score_message(&self, player: usize, points: i32, dungeon: i32) -> String {
        let player_name = self.player_name_string(player);
        let point_or_points = match points {
            1 => "point".to_string(),
            _ => "points".to_string(),
        };
        match player {
            0 => format!(
                "You score {} {} for dungeon {}",
                points, point_or_points, dungeon
            ),
            _ => format!(
                "{} scores {} {} for dungeon {}",
                player_name, points, point_or_points, dungeon
            ),
        }
    }

    fn torch_message(&mut self, player: usize) -> String {
        let player_name = self.player_name_string(player);
        match player {
            0 => "You get 3 bonus points for keeping your torch".to_string(),
            _ => format!(
                "{} gets 3 bonus points for keeping their torch",
                player_name
            ),
        }
    }

    fn show_message(&mut self) {
        let player_name = self.player_name_string(self.current_player);
        let player_possessive = match self.current_player {
            0 => "your",
            _ => "their",
        };
        let message = match self.state {
            State::LightTorch => Some(format!(
                "{} must select a card as {} torch",
                player_name, player_possessive
            )),
            State::Play => None,
            State::SpawnMonsters => Some(format!(
                "{} must select where to spawn monsters",
                player_name
            )),
        };
        let index = self.new_change();
        self.set_message(message, index);
    }

    fn player_name_string(&self, player: usize) -> String {
        match player {
            0 => "You".to_string(),
            1 => "Green".to_string(),
            2 => "Orange".to_string(),
            _ => "Purple".to_string(),
        }
    }

    fn set_message(&mut self, message: Option<String>, index: usize) {
        self.add_change(
            index,
            Change {
                change_type: ChangeType::Message,
                message,
                object_id: -1,
                dest: Location::Message,
                ..Default::default()
            },
        );
    }

    fn hide_playable(&mut self) {
        if self.changes.is_empty() {
            self.changes = vec![vec![]];
        }
        let change_index = self.changes.len() - 1;
        let cards = self.hands[0].clone();
        for card in cards {
            self.add_change(
                change_index,
                Change {
                    object_id: card.id,
                    change_type: ChangeType::HidePlayable,
                    dest: Location::Hand,
                    player: self.current_player,
                    ..Default::default()
                },
            );
        }
        self.add_change(
            change_index,
            Change {
                object_id: UNDO_SPAWN,
                change_type: ChangeType::HidePlayable,
                dest: Location::Hand,
                player: self.current_player,
                ..Default::default()
            },
        );
        self.add_change(
            change_index,
            Change {
                object_id: CONFIRM_SPAWN,
                change_type: ChangeType::HidePlayable,
                dest: Location::Hand,
                player: self.current_player,
                ..Default::default()
            },
        );
    }

    pub fn get_trick_result(&self) -> TrickResult {
        let mut card_id_to_player: HashMap<i32, usize> = HashMap::new();
        for (player, card) in self.current_trick.iter().enumerate() {
            if let Some(card) = card {
                card_id_to_player.insert(card.id, player);
            }
        }
        let mut cards: Vec<Card> = self
            .current_trick
            .iter() // Convert the Vec into an Iterator
            .filter_map(|&x| x) // filter_map will only pass through the Some values
            .collect();
        cards.sort_by_key(|c| std::cmp::Reverse(self.value_for_card(c)));
        let winning_value = cards.first().expect("there should be a winning card").value;
        let lowest_value = cards.iter().map(|c| c.value).min().unwrap();
        // Iterate over all cards played starting with the lead player
        // The player that played the lowest card last becomes the dungeon warden
        let mut dungeon_warden: usize = 0;
        for offset in 0..4 {
            let player = (self.lead_player + offset) % 4;
            let card = self.current_trick[player].unwrap();
            if card.value == lowest_value {
                dungeon_warden = player;
            }
        }

        TrickResult {
            dungeon_warden,
            movers: cards
                .iter()
                .filter(|c| c.value == winning_value)
                .map(|c| card_id_to_player[&c.id])
                .collect(),
            winning_value,
        }
    }

    pub fn value_for_card(&self, card: &Card) -> i32 {
        let lead_suit = self.get_lead_suit().unwrap();
        let mut bonus: i32 = 0;
        if card.suit == lead_suit {
            bonus += 100;
        }
        if card.suit == Suit::Dragon {
            bonus += 200;
        }
        card.value + bonus
    }
}

impl ismcts::Game for TorchlitGame {
    type Move = i32;
    type PlayerTag = usize;
    type MoveList = Vec<i32>;

    fn randomize_determination(&mut self, _observer: Self::PlayerTag) {
        // if self.experiment {
        //     return;
        // }
        let rng = &mut thread_rng();

        for p1 in 0..4 {
            for p2 in 0..4 {
                if p1 == self.current_player() || p2 == self.current_player() || p1 == p2 {
                    continue;
                }

                let mut cards1 = self.hands[p1].clone();
                let mut cards2 = self.hands[p2].clone();

                let mut torch_card_ids: Vec<i32> = vec![];

                if let Some(torch) = self.torches[p1] {
                    cards1.push(torch);
                    torch_card_ids.push(torch.id);
                }
                if let Some(torch) = self.torches[p2] {
                    cards2.push(torch);
                    torch_card_ids.push(torch.id);
                }

                let mut combined_voids: HashSet<Suit> =
                    HashSet::from_iter(self.voids[p1].iter().cloned());
                combined_voids.extend(self.voids[p2].iter());

                let mut new_hands = vec![cards1, cards2];

                // allow swapping of any cards that are not in the combined void set
                shuffle_and_divide_matching_cards(
                    |c: &Card| torch_card_ids.contains(&c.id) || !combined_voids.contains(&c.suit),
                    &mut new_hands,
                    rng,
                );

                self.hands[p1] = new_hands[0].clone();
                self.hands[p2] = new_hands[1].clone();
                if self.torches[p1].is_some() {
                    let torch = self.hands[p1].pop();
                    self.torches[p1] = torch;
                }
                if self.torches[p2].is_some() {
                    let torch = self.hands[p2].pop();
                    self.torches[p2] = torch;
                }
            }
        }
    }

    fn current_player(&self) -> Self::PlayerTag {
        self.current_player
    }

    fn next_player(&self) -> Self::PlayerTag {
        (self.current_player + 1) % 4
    }

    fn available_moves(&self) -> Self::MoveList {
        self.get_moves()
    }

    fn make_move(&mut self, mov: &Self::Move) {
        self.apply_move(*mov);
    }

    fn result(&self, player: Self::PlayerTag) -> Option<f64> {
        if self.winner.is_none() {
            None
        } else if true {
            let total_score_ratio = self.scores[player] as f64 / MAX_POINTS_PER_HAND;

            // Scale the total score to a range between -1.0 and 1.0
            let final_score = (total_score_ratio * 2.0) - 1.0;

            Some(final_score)
        } else {
            let max_score = *self.scores.iter().max().unwrap() as f64;
            let player_score = self.scores[player] as f64;

            if player_score == max_score {
                // Winner gets a positive score scaled between 0 and 1
                let final_score = player_score / MAX_POINTS_PER_HAND;
                Some(final_score)
            } else {
                // Losers get a negative score between -1.0 and 0
                let loss_penalty = (player_score - max_score) / max_score;
                Some(loss_penalty) // This will be negative
            }
        }
    }
}

pub fn get_mcts_move(game: &TorchlitGame, iterations: i32, _debug: bool) -> i32 {
    get_mcts_move_with_threads(game, iterations, 8)
}

// Servers running many games at once should use fewer threads per search
pub fn get_mcts_move_with_threads(
    game: &TorchlitGame,
    iterations: i32,
    parallel_threads: usize,
) -> i32 {
    let mut new_game = game.clone();
    new_game.no_changes = true;
    // Simulated humans don't need the undo action
    new_game.human_players = vec![];
    // reset scores for the simulation
    new_game.scores = [0; 4];
    new_game.round = 4; // force evaluation of a single hand
    let mut ismcts = IsmctsHandler::new(new_game);
    let parallel_threads = parallel_threads.max(1);
    ismcts.run_iterations(
        parallel_threads,
        (iterations as f64 / parallel_threads as f64) as usize,
    );
    ismcts.best_move().expect("should have a move to make")
}

impl Card {
    fn table_card(&self) -> TableCard {
        let suit = match self.suit {
            Suit::Goblin => "Goblin",
            Suit::Ghost => "Ghost",
            Suit::Mimic => "Mimic",
            Suit::Beholder => "Beholder",
            Suit::Skull => "Skull",
            Suit::Dragon => "Dragon",
            Suit::Ooze => "Ooze",
        };
        TableCard {
            id: self.id,
            label: format!("{} {}", suit, self.value),
            suit: suit.to_lowercase(),
        }
    }
}

impl RoomGame for TorchlitGame {
    const ID: &'static str = "torchlit";
    const NAME: &'static str = "Torchlit";
    const PLAYER_COUNTS: &'static [usize] = &[4];

    type View = PlayerView;

    fn new_room(_num_players: usize, human_players: Vec<usize>) -> Self {
        let mut game = Self::new_with_human_players(human_players);
        // Animations are built for the mobile app; rooms render from views instead
        game.no_changes = true;
        game
    }

    fn num_players(&self) -> usize {
        4
    }

    fn room_status(&self) -> RoomStatus {
        RoomStatus {
            current_player: self.current_player,
            game_over: self.winner.is_some(),
            current_is_human: self.is_human(self.current_player),
            trick_count: self.trick_count,
        }
    }

    fn player_view(&self, player: usize) -> PlayerView {
        self.view_for(player)
    }

    fn table(&self, player: usize) -> Table {
        let view = self.view_for(player);
        let hand: Vec<TableCard> = view.hand.iter().map(|c| c.table_card()).collect();
        let spawnable: Vec<TableCard> = self
            .spawnable_cards
            .iter()
            .map(|c| c.table_card())
            .collect();
        let legal_moves = view
            .legal_moves
            .iter()
            .map(|&action| match (&self.state, action) {
                (State::SpawnMonsters, CONFIRM_SPAWN) => TableMove {
                    action,
                    label: "Done spawning".to_string(),
                },
                (State::SpawnMonsters, UNDO_SPAWN) => TableMove {
                    action,
                    label: "Undo".to_string(),
                },
                (State::SpawnMonsters, _) => {
                    let mut m = TableMove::card(action, &spawnable);
                    m.label = format!("Spawn {}", m.label);
                    m
                }
                _ => TableMove::card(action, &hand),
            })
            .collect();
        let prompt = match self.state {
            State::LightTorch => "Choose a card to keep as your torch".to_string(),
            State::Play => match (view.lead_suit, self.torches[player]) {
                (Some(suit), _) => format!(
                    "Play a card (follow {} if you can)",
                    Card {
                        suit,
                        ..Default::default()
                    }
                    .table_card()
                    .suit
                ),
                (None, Some(torch)) => {
                    format!("Play a card. Your torch: {}", torch.table_card().label)
                }
                (None, None) => "Play a card".to_string(),
            },
            State::SpawnMonsters => format!(
                "Player {} spawns monsters from the trick into the dungeons",
                self.current_player + 1
            ),
        };
        Table {
            current_player: self.current_player,
            game_over: self.winner.is_some(),
            winners: self.winner.into_iter().collect(),
            prompt,
            hand,
            trick: self
                .current_trick
                .iter()
                .map(|c| c.map(|c| c.table_card()))
                .collect(),
            last_trick: self.last_trick.as_ref().map(|t| LastTrick {
                cards: t.cards.iter().map(|c| c.map(|c| c.table_card())).collect(),
                winner: t.winning_player,
            }),
            scores: self.scores.to_vec(),
            legal_moves,
        }
    }

    fn try_room_move(&mut self, player: usize, action: i32) -> Result<(), String> {
        self.try_apply_move(player, action)
    }

    fn ai_move(&self, iterations: usize, threads: usize) -> i32 {
        get_mcts_move_with_threads(self, iterations as i32, threads)
    }
}

fn human_card_sorter(a: &Card, b: &Card) -> Ordering {
    match a.suit.cmp(&b.suit) {
        Ordering::Less => Ordering::Less,
        Ordering::Greater => Ordering::Greater,
        Ordering::Equal => a.value.cmp(&b.value),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_multiplayer_random_game() {
        let mut game = TorchlitGame::new_with_human_players(vec![0, 2]);
        game.no_changes = true;
        let rng = &mut thread_rng();
        while game.winner.is_none() {
            let player = game.current_player;
            let moves = game.view_for(player).legal_moves;
            assert_eq!(moves, game.get_moves());
            // Only human players can undo spawn selections
            assert!(!moves.contains(&UNDO_SPAWN) || game.is_human(player));
            // Other players can't move out of turn
            let other = (player + 1) % 4;
            assert!(game.try_apply_move(other, moves[0]).is_err());
            let choices: Vec<i32> = moves.into_iter().filter(|m| *m != UNDO_SPAWN).collect();
            let action = *choices.choose(rng).unwrap();
            game.try_apply_move(player, action).unwrap();
        }
        assert!(game.try_apply_move(game.current_player, 0).is_err());
    }

    #[test]
    fn test_view_trick_feedback() {
        let mut game = TorchlitGame::new_with_human_players(vec![0, 1, 2, 3]);
        game.no_changes = true;
        let rng = &mut thread_rng();
        let mut tricks = 0;
        let mut hands = 0;
        while game.winner.is_none() {
            let view = game.view_for(game.current_player);
            if game.state == State::Play && game.current_trick.iter().flatten().count() == 3 {
                // The live outcome of the last card played matches the engine's trick result
                let action = *game.get_moves().choose(rng).unwrap();
                let mut after = game.clone();
                after.apply_move(action);
                let mut full = game.clone();
                let card = *full.hands[full.current_player]
                    .iter()
                    .find(|c| c.id == action)
                    .unwrap();
                full.current_trick[full.current_player] = Some(card);
                let expected = full.get_trick_result();
                let outcome = full.trick_outcome().unwrap();
                assert_eq!(outcome.winning_value, expected.winning_value);
                assert_eq!(outcome.dungeon_warden, expected.dungeon_warden);
                let mut movers = outcome.movers.clone();
                let mut expected_movers = expected.movers.clone();
                movers.sort();
                expected_movers.sort();
                assert_eq!(movers, expected_movers);
                // While the warden spawns, the view keeps showing that outcome
                let spawn_view = after.view_for(after.current_player);
                assert_eq!(after.state, State::SpawnMonsters);
                assert_eq!(spawn_view.trick_status, Some(outcome));
                assert_eq!(after.current_player, expected.dungeon_warden);
                game = after;
                continue;
            }
            if game.state == State::SpawnMonsters {
                assert!(view.trick_status.is_some());
            }
            let round = game.round;
            let choices: Vec<i32> = game
                .get_moves()
                .into_iter()
                .filter(|m| *m != UNDO_SPAWN)
                .collect();
            let scores_before = game.scores;
            let was_spawning = game.state == State::SpawnMonsters;
            let action = *choices.choose(rng).unwrap();
            let staged = game.spawnable_staged.clone();
            game.apply_move(action);
            if was_spawning && action == CONFIRM_SPAWN {
                tricks += 1;
                assert_eq!(game.trick_count, tricks);
                if game.round == round && game.winner.is_none() {
                    assert_eq!(game.last_trick.as_ref().unwrap().spawned, staged);
                }
            }
            if game.round != round || game.winner.is_some() {
                hands += 1;
                let result = game.last_hand.clone().unwrap();
                assert_eq!(result.round, round);
                for p in 0..4 {
                    assert_eq!(result.points[p], game.scores[p] - scores_before[p]);
                }
            }
        }
        assert_eq!(hands, 3);
    }

    #[test]
    fn test_view_hides_other_players_cards() {
        let mut game = TorchlitGame::new_with_human_players(vec![0, 1, 2, 3]);
        for _ in 0..4 {
            let action = game.get_moves()[0];
            game.apply_move(action);
        }
        let view = game.view_for(1);
        let json = serde_json::to_string(&view).unwrap();
        let hidden = game.hands[0]
            .iter()
            .chain(game.hands[2].iter())
            .chain(game.hands[3].iter())
            .chain([0, 2, 3].iter().filter_map(|p| game.torches[*p].as_ref()));
        for card in hidden {
            assert!(!json.contains(&format!("\"id\":{},", card.id)));
        }
        assert_eq!(view.hand.len(), game.hands[1].len());
        assert_eq!(view.torch, game.torches[1]);
        assert_eq!(view.has_torch, [true; 4]);
        assert!(view.legal_moves.is_empty() == (game.current_player != 1));
    }

    #[test]
    fn test_ai_move_with_human_players() {
        let mut game = TorchlitGame::new_with_human_players(vec![0]);
        while game.current_player == 0 {
            let action = game.get_moves()[0];
            game.apply_move(action);
        }
        let action = get_mcts_move_with_threads(&game, 100, 2);
        assert!(game.get_moves().contains(&action));
    }

    #[test]
    fn test_deck() {
        let d = TorchlitGame::deck();
        assert_eq!(d.len(), 56);
    }

    #[derive(Debug)]
    struct TrickResultTestCase {
        description: String,
        current_trick: [Option<Card>; 4],
        lead_player: usize,
        expected_result: TrickResult,
    }

    #[test]
    fn test_trick_result() {
        let test_cases = [
            TrickResultTestCase {
                description: "Highest dragon wins the trick".to_string(),
                lead_player: 2,
                current_trick: [
                    Some(Card {
                        suit: Suit::Dragon,
                        value: 0,
                        id: 1,
                        dropped_torch: false,
                    }),
                    Some(Card {
                        id: 2,
                        value: 5,
                        suit: Suit::Beholder,
                        dropped_torch: false,
                    }),
                    Some(Card {
                        id: 3,
                        value: 6,
                        suit: Suit::Goblin,
                        dropped_torch: false,
                    }),
                    Some(Card {
                        id: 3,
                        value: 1,
                        suit: Suit::Goblin,
                        dropped_torch: false,
                    }),
                ],
                expected_result: TrickResult {
                    dungeon_warden: 0,
                    movers: vec![0],
                    winning_value: 0,
                },
            },
            TrickResultTestCase {
                description: "Highest lead card wins, last player to play lowest card is warden"
                    .to_string(),
                lead_player: 1,
                current_trick: [
                    Some(Card {
                        suit: Suit::Ghost,
                        value: 1,
                        id: 0,
                        dropped_torch: false,
                    }),
                    Some(Card {
                        suit: Suit::Goblin,
                        value: 1,
                        id: 1,
                        dropped_torch: false,
                    }),
                    Some(Card {
                        id: 2,
                        value: 1,
                        suit: Suit::Skull,
                        dropped_torch: false,
                    }),
                    Some(Card {
                        id: 3,
                        value: 1,
                        suit: Suit::Goblin,
                        dropped_torch: false,
                    }),
                ],
                expected_result: TrickResult {
                    dungeon_warden: 0,
                    movers: vec![1, 3, 0, 2],
                    winning_value: 1,
                },
            },
        ];
        for test_case in test_cases {
            let mut game = TorchlitGame::new();
            game.lead_player = test_case.lead_player;
            game.current_trick = test_case.current_trick;
            assert_eq!(
                game.get_trick_result(),
                test_case.expected_result,
                "{} {:?}",
                test_case.description,
                test_case
            );
        }
    }
}
