/*
Game: Kansas City: The Trick-Taking Game
Designer: Chris Wray
BoardGameGeek: https://boardgamegeek.com/boardgame/424451/kansas-city-the-trick-taking-game
*/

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

const SKIP_TRUMP_PROMOTION: i32 = -1;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum State {
    #[default]
    // Passing cards
    PassCard,
    // Trick play
    Play,
    // Optionally select a card from your hand to convert it to trump
    OptionallyPromoteTrump,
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
    Stars = 0,
    Spades = 1,
    Moons = 2,
    Hearts = 3,
    Diamonds = 4,
    Clubs = 5,
    Triangles = 6,
    Trump = 7,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum Location {
    #[default]
    Deck,
    Hand,
    Play,
    TricksTaken,
    Score,
    ReorderHand,
    TrickAndScoreCounter,
    PassCard,
    Message,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct Card {
    id: i32,
    suit: Suit,
    value: i32,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, Hash, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ChangeType {
    #[default]
    Deal,
    Play,
    TricksToWinner,
    Faceup,
    PromoteToTrump,
    Shuffle,
    Score,
    ShowPlayable,
    HidePlayable,
    OptionalPause,
    ShowWinningCard,
    GameOver,
    Reorder,
    // Update the counter showing how many tricks were won
    // and what potential score this would give the player
    UpdateTricksWonAndCurrentPoints,
    PassCard,
    Message,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    #[serde(rename(serialize = "type", deserialize = "type"))]
    pub change_type: ChangeType,
    object_id: i32,
    dest: Location,
    tricks_taken: i32,
    start_score: i32,
    end_score: i32,
    offset: usize,
    player: usize,
    length: usize,
    // How many points the player will win if they maintain
    // the current number of tricks they won
    current_points: i32,
    message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Eq)]
#[serde(rename_all = "camelCase")]
struct BidOption {
    id: i32,
    description: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KansasCityGame {
    // Current game state
    pub state: State,
    // Which player is making a move now
    pub current_player: usize, // 0 - 3
    // Player who led the current trick
    pub lead_player: usize,
    // Cards each player has played in the current trick
    pub current_trick: [Option<Card>; 4],
    // Cards in each player's hand
    pub hands: [Vec<Card>; 4],
    // Voids revealed when a player couldn't follow a lead card - only applies
    // to hand - not to straw piles - used to determine possible hands
    pub voids: [Vec<Suit>; 4],
    // Total number of tricks taken for the current hand
    pub tricks_taken: [i32; 4],
    // Player who starts the next hand
    pub dealer: usize,
    // List of list of animations to run after a move is made to get from the current state to the next state
    pub changes: Vec<Vec<Change>>,
    // When running simulations we save time by not creating vecs and structs to be added to the change animation list
    pub no_changes: bool,
    // Current score of the game
    pub scores: [i32; 4],
    // Game winner
    pub winner: Option<usize>,
    // Use experimental reward function for comparison
    pub experiment: bool,
    // Current round
    pub round: usize,
    // Cards that have been flipped over to be used as trump
    pub converted_to_trump: [Vec<Card>; 4],
    // Cards from player at index that were passed to clockwise opponent
    pub passed_cards: [Vec<Card>; 4],
    // Which player is the human player
    pub human_player: Option<usize>,
    // Seats played by humans in a multiplayer room (they may take back cards selected to pass)
    #[serde(default)]
    pub human_players: Vec<usize>,
    // Tricks completed this game
    #[serde(default)]
    pub trick_count: usize,
    // The last completed trick and who won it
    #[serde(default)]
    pub last_trick: Option<([Option<Card>; 4], usize)>,
}

impl KansasCityGame {
    pub fn new() -> Self {
        let mut game = Self {
            no_changes: false,
            ..Default::default()
        };
        let mut rng = rand::thread_rng();
        game.dealer = rng.gen_range(0..=3);
        game.deal();
        game
    }

    pub fn new_with_human_player(human_player: usize) -> Self {
        let mut game = Self::new();
        game.human_player = Some(human_player);
        game
    }

    // Called at the start of a game and when a new hand is dealt
    pub fn deal(&mut self) {
        self.state = State::PassCard;
        self.tricks_taken = [0, 0, 0, 0];
        self.round += 1;
        self.hands = [vec![], vec![], vec![], vec![]];
        self.converted_to_trump = [vec![], vec![], vec![], vec![]];
        self.passed_cards = [vec![], vec![], vec![], vec![]];
        self.current_player = self.dealer;
        self.lead_player = self.current_player;
        self.current_trick = [None; 4];
        self.dealer = (self.dealer + 1) % 4;
        self.voids = [vec![], vec![], vec![], vec![]];
        let mut cards = KansasCityGame::deck();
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
        let mut deck: Vec<Card> = vec![];
        let mut id = 0;
        for suit in all::<Suit>() {
            if suit == Suit::Trump {
                continue;
            }
            for value in 1..=8 {
                deck.push(Card { id, value, suit });
                id += 1;
            }
        }
        deck.shuffle(&mut thread_rng());
        deck
    }

    pub fn trick_winner(&self) -> usize {
        self.get_winner(
            self.current_trick[self.lead_player].unwrap().suit,
            &self.current_trick,
        )
    }

    pub fn get_moves(self: &KansasCityGame) -> Vec<i32> {
        match self.state {
            State::PassCard => {
                if self.is_human(self.current_player) {
                    let mut moves = self.current_player_card_ids();
                    moves.extend(self.passed_cards[self.current_player].iter().map(|c| c.id));
                    moves
                } else {
                    self.current_player_card_ids()
                }
            }
            State::OptionallyPromoteTrump => {
                let mut promote_ids = self.promotable_card_ids();
                promote_ids.insert(0, SKIP_TRUMP_PROMOTION);
                promote_ids
            }
            State::Play => self.playable_card_ids(),
        }
    }

    pub fn is_human(&self, player: usize) -> bool {
        self.human_player == Some(player) || self.human_players.contains(&player)
    }

    pub fn promotable_card_ids(&self) -> Vec<i32> {
        let active_trump_values: HashSet<i32> = self
            .hands
            .concat()
            .iter()
            .filter(|c| c.suit == Suit::Trump)
            .map(|c| c.value)
            .collect();
        return self.hands[self.current_player]
            .iter()
            .filter(|c| c.suit != Suit::Trump && !active_trump_values.contains(&c.value))
            .map(|c| c.id)
            .collect();
    }

    pub fn current_player_card_ids(&self) -> Vec<i32> {
        self.hands[self.current_player]
            .iter()
            .map(|c| c.id)
            .collect()
    }

    pub fn playable_card_ids(&self) -> Vec<i32> {
        // Must follow
        if self.current_trick[self.lead_player].is_some() {
            let lead_suit = self.current_trick[self.lead_player].unwrap().suit;
            let moves: Vec<i32> = self.hands[self.current_player]
                .iter()
                .filter(|c| c.suit == lead_suit)
                .map(|c| c.id)
                .collect();
            if !moves.is_empty() {
                return moves;
            }
        }
        self.current_player_card_ids()
    }

    fn apply_move_internal(&mut self, action: i32) {
        match self.state {
            State::PassCard => {
                if let Some(pos) = self.passed_cards[self.current_player]
                    .iter()
                    .position(|c| c.id == action)
                {
                    // Player is trying to deselect a passed card
                    // Only the human player should take this action
                    let card = self.passed_cards[self.current_player].remove(pos);
                    self.hands[self.current_player].push(card);
                    self.sort_hand(self.current_player);
                    self.reorder_hand(self.current_player, false);

                    let passed_cards = &self.passed_cards[self.current_player].clone();

                    for (index, card) in passed_cards.iter().enumerate() {
                        self.add_change(
                            0,
                            Change {
                                change_type: ChangeType::PassCard,
                                object_id: card.id,
                                dest: Location::PassCard,
                                player: self.current_player,
                                offset: index,
                                ..Default::default()
                            },
                        );
                    }

                    return;
                }

                let pos = self.hands[self.current_player]
                    .iter()
                    .position(|c| c.id == action)
                    .unwrap();
                let card = self.hands[self.current_player].remove(pos);

                self.add_change(
                    0,
                    Change {
                        change_type: ChangeType::PassCard,
                        object_id: action,
                        dest: Location::PassCard,
                        player: self.current_player,
                        offset: self.passed_cards[self.current_player].len(),
                        ..Default::default()
                    },
                );

                self.sort_hand(self.current_player);
                self.reorder_hand(self.current_player, false);

                self.passed_cards[self.current_player].push(card);

                if self.passed_cards[self.current_player].len() >= 3 {
                    self.current_player = (self.current_player + 1) % 4;
                    if self.passed_cards[self.current_player].len() >= 3 {
                        // All players have selected cards to pass, actually pass the cards
                        for player in 0..4 {
                            self.new_change();
                            let receiving_player = (player + 1) % 4;
                            if receiving_player == 0 && !self.no_changes {
                                let passed_cards = self.passed_cards[player].clone();
                                for (pass_index, card) in passed_cards.iter().enumerate() {
                                    self.add_change(
                                        player,
                                        Change {
                                            change_type: ChangeType::PassCard,
                                            object_id: card.id,
                                            dest: Location::PassCard,
                                            player: 0,
                                            offset: pass_index,
                                            ..Default::default()
                                        },
                                    );
                                }
                                self.set_message(Some("Cards received from East".to_string()), 0);
                                self.add_change(
                                    3,
                                    Change {
                                        change_type: ChangeType::OptionalPause,
                                        object_id: 0,
                                        dest: Location::Play,
                                        ..Default::default()
                                    },
                                );
                            }
                            self.hands[receiving_player].extend(self.passed_cards[player].iter());
                            self.sort_hand(receiving_player);
                            self.reorder_hand(receiving_player, false);
                        }
                        // Move to play state
                        self.state = State::Play;
                    }
                }
            }
            State::OptionallyPromoteTrump => {
                if action != SKIP_TRUMP_PROMOTION {
                    let index = self.new_change();
                    for hand_card in self.hands[self.current_player].iter_mut() {
                        if hand_card.id == action {
                            // Keep a copy of the card before it is converted to trump
                            self.converted_to_trump[self.current_player].push(*hand_card);
                            hand_card.suit = Suit::Trump;
                        }
                    }
                    self.add_change(
                        index,
                        Change {
                            change_type: ChangeType::PromoteToTrump,
                            dest: Location::Hand,
                            player: self.current_player,
                            object_id: action,
                            ..Default::default()
                        },
                    );
                    self.sort_hand(self.current_player);
                    self.reorder_hand(self.current_player, true);
                }

                loop {
                    self.current_player = (self.current_player + 1) % 4;
                    if self.current_player == self.lead_player {
                        self.state = State::Play;
                        break;
                    }
                    if self.get_moves().len() == 1 {
                        // Don't present an option to select a trump card
                        // to players that can only pass
                        continue;
                    }
                    break;
                }
            }
            State::Play => {
                let lead_suit =
                    self.current_trick[self.lead_player].map(|lead_card| lead_card.suit);

                let pos = self.hands[self.current_player]
                    .iter()
                    .position(|c| c.id == action)
                    .unwrap();
                let card = self.hands[self.current_player].remove(pos);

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

                if let Some(suit) = lead_suit {
                    if Some(card.suit) != lead_suit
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

                    let trick_winner = self.trick_winner();
                    self.lead_player = trick_winner;
                    self.current_player = (trick_winner + 1) % 4;
                    self.tricks_taken[trick_winner] += 1;
                    self.trick_count += 1;
                    self.last_trick = Some((self.current_trick, trick_winner));

                    // Report scored 4s
                    let points: i32 = self
                        .current_trick
                        .iter()
                        .filter(|c| c.unwrap().value == 4)
                        .count() as i32
                        * 2;

                    let index = self.new_change();

                    if points > 0 {
                        self.add_change(
                            index,
                            Change {
                                change_type: ChangeType::Score,
                                object_id: self.lead_player as i32,
                                player: self.lead_player,
                                dest: Location::Score,
                                start_score: self.scores[self.lead_player],
                                end_score: self.scores[self.lead_player] + points,
                                ..Default::default()
                            },
                        );
                        // Record score change
                        self.scores[self.lead_player] += points;
                    }

                    self.state = State::OptionallyPromoteTrump;

                    self.add_change(
                        index,
                        Change {
                            change_type: ChangeType::ShowWinningCard,
                            object_id: self.current_trick[trick_winner].unwrap().id,
                            dest: Location::Play,
                            ..Default::default()
                        },
                    );
                    self.add_change(
                        index,
                        Change {
                            change_type: ChangeType::OptionalPause,
                            object_id: 0,
                            dest: Location::Play,
                            ..Default::default()
                        },
                    );

                    // Animate potential earned score and tricks to winner
                    let change_index = self.new_change();

                    self.add_change(
                        change_index,
                        Change {
                            change_type: ChangeType::UpdateTricksWonAndCurrentPoints,
                            dest: Location::TrickAndScoreCounter,
                            player: trick_winner,
                            tricks_taken: self.tricks_taken[trick_winner],
                            current_points: self
                                .points_for_tricks_taken(self.tricks_taken[trick_winner]),
                            ..Default::default()
                        },
                    );

                    for card in self.current_trick {
                        self.add_change(
                            change_index,
                            Change {
                                change_type: ChangeType::TricksToWinner,
                                object_id: card.unwrap().id,
                                dest: Location::TricksTaken,
                                player: trick_winner,
                                tricks_taken: self.tricks_taken[trick_winner],
                                ..Default::default()
                            },
                        );
                    }

                    // Clear trick
                    self.current_trick = [None; 4];

                    if self.hands.iter().all(|x| x.is_empty()) {
                        // The hand is over

                        // Update scores
                        let score_index = self.new_change();
                        for player in 0..4 {
                            let points = self.points_for_tricks_taken(self.tricks_taken[player]);
                            // Report the score change to the UI
                            self.add_change(
                                score_index,
                                Change {
                                    change_type: ChangeType::Score,
                                    object_id: player as i32,
                                    player,
                                    dest: Location::Score,
                                    start_score: self.scores[player],
                                    end_score: self.scores[player] + points,
                                    ..Default::default()
                                },
                            );
                            // Record score change
                            self.scores[player] += points;
                        }

                        // Check if the game is over
                        if self.round >= 3 {
                            let max_score = self.scores.iter().max().unwrap();
                            for player in 0..4 {
                                // 0 is first so human player will win ties
                                if self.scores[player] == *max_score {
                                    self.winner = Some(player);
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
                            }
                        }
                        self.deal();
                    }
                }
            }
        }
    }

    pub fn apply_move(&mut self, action: i32) {
        self.changes = vec![vec![]]; // card from player to table
        if !self.get_moves().contains(&action) {
            // return the same game with no animations when an invalid move is made
            return;
        }
        self.apply_move_internal(action);
        self.show_playable();
        self.show_message();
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
        self.hands[player].sort_by(if player == 0 {
            human_card_sorter
        } else {
            opponent_card_sorter
        });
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
        if self.current_player == 0 {
            let moves = self.get_moves();
            let passed_cards: HashSet<i32> =
                HashSet::from_iter(self.passed_cards[0].iter().map(|c| c.id));
            for id in moves {
                if passed_cards.contains(&id) {
                    continue;
                }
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

    fn show_message(&mut self) {
        let player_name = self.player_name_string();
        let message = match self.state {
            State::PassCard => Some(format!(
                "{} must select 3 cards to pass clockwise",
                player_name
            )),
            State::Play => None,
            State::OptionallyPromoteTrump => Some(format!(
                "{} may select a card to promote to trump",
                player_name
            )),
        };
        let index = self.new_change();
        self.set_message(message, index);
    }

    fn player_name_string(&mut self) -> String {
        match self.current_player {
            0 => "You".to_string(),
            1 => "West".to_string(),
            2 => "North".to_string(),
            _ => "East".to_string(),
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
                object_id: SKIP_TRUMP_PROMOTION,
                change_type: ChangeType::HidePlayable,
                dest: Location::Hand,
                player: self.current_player,
                ..Default::default()
            },
        );
    }

    pub fn get_winner(&self, lead_suit: Suit, trick: &[Option<Card>; 4]) -> usize {
        let mut card_id_to_player: HashMap<i32, usize> = HashMap::new();
        for (player, card) in trick.iter().enumerate() {
            if let Some(card) = card {
                card_id_to_player.insert(card.id, player);
            }
        }
        let mut cards: Vec<Card> = trick
            .iter() // Convert the Vec into an Iterator
            .filter_map(|&x| x) // filter_map will only pass through the Some values
            .collect();
        cards.sort_by_key(|c| std::cmp::Reverse(self.value_for_card(lead_suit, c)));
        *card_id_to_player
            .get(&cards.first().expect("there should be a winning card").id)
            .expect("cards_to_player missing card")
    }

    pub fn value_for_card(&self, lead_suit: Suit, card: &Card) -> i32 {
        let mut bonus: i32 = 0;
        if card.suit == lead_suit {
            bonus += 100;
        }
        if card.suit == Suit::Trump {
            bonus += 200;
        }
        card.value + bonus
    }

    #[inline]
    pub fn points_for_tricks_taken(&self, tricks_taken: i32) -> i32 {
        match tricks_taken {
            1 => 5,
            2 => 10,
            3 => 15,
            4 => 5,
            _ => 0,
        }
    }
}

impl ismcts::Game for KansasCityGame {
    type Move = i32;
    type PlayerTag = usize;
    type MoveList = Vec<i32>;

    fn randomize_determination(&mut self, _observer: Self::PlayerTag) {
        let rng = &mut thread_rng();

        let _known_pass_cards = self.passed_cards[self.current_player].clone();
        let _known_pass_cards_player = (self.current_player + 1) % 4;
        // TODO: handle random determination taking into account known passed cards

        for p1 in 0..4 {
            for p2 in 0..4 {
                if p1 == self.current_player() || p2 == self.current_player() {
                    // Don't swap current player's cards - player knows exactly what they have
                    // and which cards they converted to trump
                    continue;
                }
                // Swap with cards converted to trump so opponents don't know
                // which cards have been converted to trump just like a human
                // player in their position

                let voids: HashSet<Suit> = HashSet::from_iter(self.voids[p1].iter().cloned());

                let mut new_hands =
                    vec![self.hands[p1].clone(), self.converted_to_trump[p2].clone()];

                for value in 1..=8 {
                    shuffle_and_divide_matching_cards(
                        |c: &Card| {
                            // Trump cards are visible - do not swap
                            c.suit != Suit::Trump
                                 // Do not swap cards where the player has a known void in that suit
                                && !voids.contains(&c.suit)
                                // It's not known which cards were played facedown as trump so we randomly
                                // redistribute cards played as trump into players' hands
                                && c.value == value
                        },
                        &mut new_hands,
                        rng,
                    );
                }

                self.hands[p1] = new_hands[0].clone();
                self.converted_to_trump[p2] = new_hands[1].clone();

                if p1 == p2 {
                    continue;
                }

                let mut combined_voids: HashSet<Suit> =
                    HashSet::from_iter(self.voids[p1].iter().cloned());
                combined_voids.extend(self.voids[p2].iter());

                let mut new_hands = vec![self.hands[p1].clone(), self.hands[p2].clone()];

                for value in 1..=8 {
                    shuffle_and_divide_matching_cards(
                        |c: &Card| {
                            // Trump cards are visible - do not swap
                            c.suit != Suit::Trump
                                 // Do not swap cards where one player has a known void in that suit
                                && !combined_voids.contains(&c.suit)
                                // Values are visible on the backs of cards, only exchange
                                // cards with the same value
                                && c.value == value
                        },
                        &mut new_hands,
                        rng,
                    );
                }

                self.hands[p1] = new_hands[0].clone();
                self.hands[p2] = new_hands[1].clone();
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
            // the hand is not over
            None
        } else if !self.experiment {
            // Get the player's total score
            let total_score = self.scores[player];
            let total_score_ratio = total_score as f64 / 29.0; // Maximum possible score is 29 (15 for tricks + 14 for 4 cards)

            // Scale the total score to a range between -1.0 and 1.0
            let final_score = (total_score_ratio * 2.0) - 1.0;

            Some(final_score)
        } else {
            let current_player_score = self.scores[player] as f64;
            let other_player_score = *self
                .scores
                .iter()
                .enumerate()
                .filter(|(p, _)| *p != self.current_player)
                .max()
                .unwrap()
                .1 as f64;
            let score_difference = current_player_score - other_player_score;
            if current_player_score >= other_player_score {
                Some(0.8 + ((score_difference / 10.0) * 0.2))
            } else {
                Some(0.2 + ((score_difference / 10.0) * 0.2))
            }
        }
    }
}

pub fn get_mcts_move(game: &KansasCityGame, iterations: i32, debug: bool) -> i32 {
    let mut new_game = game.clone();
    new_game.no_changes = true;
    // reset scores for the simulation
    new_game.scores = [0; 4];
    new_game.round = 6; // force evaluation of a single hand
    let mut ismcts = IsmctsHandler::new(new_game);
    let parallel_threads: usize = 8;
    ismcts.run_iterations(
        parallel_threads,
        (iterations as f64 / parallel_threads as f64) as usize,
    );
    if debug {
        // println!("-------");
        // ismcts.debug_children();
        // println!("-------");
    }
    ismcts.best_move().expect("should have a move to make")
}

// The back of a card in another player's hand: its value is printed there,
// and a card promoted to trump is turned face up
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CardBack {
    pub value: i32,
    pub trump: bool,
}

// State as seen by one player in a multiplayer room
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
    // Only this player's hand is visible face up
    pub hand: Vec<Card>,
    // Every hand as seen from the back (this player's included)
    pub hand_backs: [Vec<CardBack>; 4],
    // Cards this player selected to pass clockwise
    pub passed_cards: Vec<Card>,
    // Cards this player received (once everyone has passed)
    pub received_cards: Vec<Card>,
    // This player's cards promoted to trump, as they were before promotion
    pub converted_to_trump: Vec<Card>,
    pub current_trick: [Option<Card>; 4],
    pub last_trick: Option<([Option<Card>; 4], usize)>,
    pub lead_suit: Option<Suit>,
    pub tricks_taken: [i32; 4],
    pub voids: [Vec<Suit>; 4],
    pub trick_count: usize,
    // Empty unless this player can move now
    pub legal_moves: Vec<i32>,
}

impl KansasCityGame {
    pub fn view_for(&self, player: usize) -> PlayerView {
        let mut hand = self.hands[player].clone();
        hand.sort_by(human_card_sorter);
        let hand_backs = [0, 1, 2, 3].map(|p| {
            let mut cards = self.hands[p].clone();
            cards.sort_by(opponent_card_sorter);
            cards
                .iter()
                .map(|c| CardBack {
                    value: c.value,
                    trump: c.suit == Suit::Trump,
                })
                .collect()
        });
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
            hand_backs,
            passed_cards: self.passed_cards[player].clone(),
            received_cards: if self.state == State::PassCard {
                vec![]
            } else {
                self.passed_cards[(player + 3) % 4].clone()
            },
            converted_to_trump: self.converted_to_trump[player].clone(),
            current_trick: self.current_trick,
            last_trick: self.last_trick,
            lead_suit: self.current_trick[self.lead_player].map(|c| c.suit),
            tricks_taken: self.tricks_taken,
            voids: self.voids.clone(),
            trick_count: self.trick_count,
            legal_moves: if self.winner.is_none() && player == self.current_player {
                self.get_moves()
            } else {
                vec![]
            },
        }
    }

    // Every seat with the top score once the game is over (ties share the win)
    fn winners(&self) -> Vec<usize> {
        if self.winner.is_none() {
            return vec![];
        }
        let best = *self.scores.iter().max().unwrap();
        (0..4).filter(|&p| self.scores[p] == best).collect()
    }
}

impl Card {
    fn table_card(&self) -> TableCard {
        let suit = format!("{:?}", self.suit);
        TableCard {
            id: self.id,
            label: format!("{} {}", suit, self.value),
            suit: suit.to_lowercase(),
        }
    }
}

impl RoomGame for KansasCityGame {
    const ID: &'static str = "kansascity";
    const NAME: &'static str = "Kansas City";
    const PLAYER_COUNTS: &'static [usize] = &[4];

    type View = PlayerView;

    fn new_room(_num_players: usize, human_players: Vec<usize>) -> Self {
        let mut game = Self {
            no_changes: true,
            human_players,
            ..Default::default()
        };
        game.dealer = rand::thread_rng().gen_range(0..4);
        game.deal();
        game.changes = vec![];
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
        let passed: Vec<TableCard> = view.passed_cards.iter().map(|c| c.table_card()).collect();
        let legal_moves = view
            .legal_moves
            .iter()
            .map(|&action| match self.state {
                _ if action == SKIP_TRUMP_PROMOTION => {
                    TableMove::new(action, "Don't promote a card")
                }
                State::PassCard if passed.iter().any(|c| c.id == action) => {
                    let mut m = TableMove::card(action, &passed);
                    m.label = format!("Take back {}", m.label);
                    m
                }
                State::OptionallyPromoteTrump => {
                    let mut m = TableMove::card(action, &hand);
                    m.label = format!("Promote {} to trump", m.label);
                    m
                }
                _ => TableMove::card(action, &hand),
            })
            .collect();
        let action = match self.state {
            State::PassCard => {
                let selected: Vec<String> = passed.iter().map(|c| c.label.clone()).collect();
                format!(
                    "Pass 3 cards to player {} (selected: {})",
                    (player + 1) % 4 + 1,
                    if selected.is_empty() {
                        "none".to_string()
                    } else {
                        selected.join(", ")
                    }
                )
            }
            State::Play => "Play a card".to_string(),
            State::OptionallyPromoteTrump => format!(
                "Player {} may promote a card to trump (its value must not be trump already)",
                self.current_player + 1
            ),
        };
        let backs: Vec<String> = (0..4)
            .filter(|&p| p != player)
            .map(|p| {
                let values: Vec<String> = view.hand_backs[p]
                    .iter()
                    .map(|b| {
                        if b.trump {
                            format!("T{}", b.value)
                        } else {
                            b.value.to_string()
                        }
                    })
                    .collect();
                format!("player {}: {}", p + 1, values.join(" "))
            })
            .collect();
        let received: Vec<String> = view
            .received_cards
            .iter()
            .map(|c| c.table_card().label)
            .collect();
        let mut details = vec![
            action,
            format!("Hand {} of 3", self.round),
            format!(
                "Tricks taken: you {} (worth {})",
                self.tricks_taken[player],
                self.points_for_tricks_taken(self.tricks_taken[player])
            ),
            "Each 4 won scores 2; 1/2/3/4 tricks score 5/10/15/5, more score 0".to_string(),
            format!("Card backs: {}", backs.join("; ")),
        ];
        if !received.is_empty() {
            details.push(format!("You received {}", received.join(", ")));
        }
        Table {
            current_player: self.current_player,
            game_over: self.winner.is_some(),
            winners: self.winners(),
            prompt: details.join(". "),
            hand,
            trick: self
                .current_trick
                .iter()
                .map(|c| c.map(|c| c.table_card()))
                .collect(),
            last_trick: self.last_trick.map(|(cards, winner)| LastTrick {
                cards: cards.iter().map(|c| c.map(|c| c.table_card())).collect(),
                winner,
            }),
            scores: self.scores.to_vec(),
            legal_moves,
        }
    }

    fn try_room_move(&mut self, player: usize, action: i32) -> Result<(), String> {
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
        // The mobile app's animations aren't used by rooms
        self.changes = vec![];
        Ok(())
    }

    fn ai_move(&self, iterations: usize, threads: usize) -> i32 {
        let mut game = self.clone();
        game.no_changes = true;
        // Simulated humans don't take back passed cards
        game.human_players = vec![];
        game.human_player = None;
        // Evaluate a single hand, as get_mcts_move does
        game.scores = [0; 4];
        game.round = 6;
        let mut ismcts = IsmctsHandler::new(game);
        ismcts.run_iterations(threads, (iterations / threads).max(1));
        ismcts.best_move().expect("should have a move to make")
    }
}

fn human_card_sorter(a: &Card, b: &Card) -> Ordering {
    match a.suit.cmp(&b.suit) {
        Ordering::Less => Ordering::Less,
        Ordering::Greater => Ordering::Greater,
        Ordering::Equal => a.value.cmp(&b.value),
    }
}

fn opponent_card_sorter(a: &Card, b: &Card) -> Ordering {
    if a.suit != b.suit && a.suit == Suit::Trump {
        Ordering::Greater
    } else if a.suit != b.suit && b.suit == Suit::Trump {
        Ordering::Less
    } else {
        a.value.cmp(&b.value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_deck() {
        let d = KansasCityGame::deck();
        assert_eq!(d.len(), 56);
    }

    #[derive(Debug)]
    struct TrickWinnerTestCase {
        description: String,
        current_trick: [Option<Card>; 4],
        lead_player: usize,
        expected_winner: usize,
    }

    #[test]
    fn test_trick_winner() {
        let test_cases = [
            TrickWinnerTestCase {
                description: "Highest trump card wins".to_string(),
                lead_player: 0,
                current_trick: [
                    Some(Card {
                        suit: Suit::Triangles,
                        value: 3,
                        id: 0,
                    }),
                    Some(Card {
                        suit: Suit::Trump,
                        value: 10,
                        id: 1,
                    }),
                    Some(Card {
                        id: 2,
                        value: 3,
                        suit: Suit::Clubs,
                    }),
                    Some(Card {
                        id: 3,
                        value: 2,
                        suit: Suit::Clubs,
                    }),
                ],
                expected_winner: 1,
            },
            TrickWinnerTestCase {
                description: "Highest lead suit wins".to_string(),
                lead_player: 0,
                current_trick: [
                    Some(Card {
                        suit: Suit::Triangles,
                        value: 3,
                        id: 0,
                    }),
                    Some(Card {
                        suit: Suit::Spades,
                        value: 10,
                        id: 1,
                    }),
                    Some(Card {
                        id: 2,
                        value: 8,
                        suit: Suit::Triangles,
                    }),
                    Some(Card {
                        id: 3,
                        value: 2,
                        suit: Suit::Clubs,
                    }),
                ],
                expected_winner: 2,
            },
        ];
        for test_case in test_cases {
            let mut game = KansasCityGame::new();
            game.lead_player = test_case.lead_player;
            game.current_trick = test_case.current_trick;
            assert_eq!(
                game.trick_winner(),
                test_case.expected_winner,
                "{} {:?}",
                test_case.description,
                test_case
            );
        }
    }
}
