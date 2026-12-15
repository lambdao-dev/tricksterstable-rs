/*
Game: Otter
Designer: Dylan Coyle
BoardGameGeek: https://boardgamegeek.com/boardgame/425532/otter
*/

use std::cmp::{max, min};

use enum_iterator::{all, Sequence};
use rand::prelude::SliceRandom;
use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use serde::{Deserialize, Serialize};

use crate::room::{RoomGame, RoomStatus, Table, TableCard, TableMove};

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
    Finstin = 0,
    Stardon = 1,
    Clawson = 2,
    Shelldon = 3,
    Todd = 4,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct Card {
    id: i32,
    pub suit: Suit,
    value: i32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub enum HeadType {
    Higher = 100,
    Lower = 101,
    Near = 102,
    Far = 103,
    Odd = 104,
    Even = 105,
    Inside = 106,
    Outside = 107,
    Shallow = 108,
    Deep = 109,
}

impl HeadType {
    pub fn name(&self) -> String {
        match self {
            HeadType::Higher => "Higher".to_string(),
            HeadType::Lower => "Lower".to_string(),
            HeadType::Odd => "Odd".to_string(),
            HeadType::Even => "Even".to_string(),
            HeadType::Deep => "Deep".to_string(),
            HeadType::Shallow => "Shallow".to_string(),
            HeadType::Near => "Near".to_string(),
            HeadType::Far => "Far".to_string(),
            HeadType::Inside => "Inside".to_string(),
            HeadType::Outside => "Outside".to_string(),
        }
    }

    pub fn legal_play(
        &self,
        played_card: &Card,
        current_card: Card,
        other_cards: Vec<Card>,
    ) -> bool {
        match self {
            HeadType::Higher => played_card.value > current_card.value,
            HeadType::Lower => played_card.value < current_card.value,
            HeadType::Odd => played_card.value % 2 == 1,
            HeadType::Even => played_card.value % 2 == 0,
            HeadType::Deep => played_card.value + other_cards[0].value + other_cards[1].value > 20,
            HeadType::Shallow => {
                played_card.value + other_cards[0].value + other_cards[1].value < 20
            }
            HeadType::Near => {
                played_card.value >= current_card.value - 2
                    && played_card.value <= current_card.value + 2
            }
            HeadType::Far => {
                played_card.value <= current_card.value - 3
                    || played_card.value >= current_card.value + 3
            }
            HeadType::Inside => {
                played_card.value > min(other_cards[0].value, other_cards[1].value)
                    && played_card.value < max(other_cards[0].value, other_cards[1].value)
            }
            HeadType::Outside => {
                played_card.value < min(other_cards[0].value, other_cards[1].value)
                    || played_card.value > max(other_cards[0].value, other_cards[1].value)
            }
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct HeadCard {
    id: i32,
    front: HeadType,
    back: HeadType,
}

impl HeadCard {
    pub fn flip(&mut self) {
        (self.front, self.back) = (self.back, self.front);
    }

    pub fn name(&self) -> String {
        format!("{}/{}", self.front.name(), self.back.name())
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub enum State {
    SelectTummyOrHead,
    SelectTummy,
    SelectHead,
    GameOverWin,
    GameOverLose,
}

// Undo functionality constants
const UNDO: i32 = -2;

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, Hash, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Location {
    #[default]
    Deck,
    Hand,
    TummyCards,
    HeadCards,
    Piles,
    Score,
    Message,
    LuckyStones,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, Hash, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ChangeType {
    #[default]
    Deal,
    Play,
    Shuffle,
    ShowPlayable,
    HidePlayable,
    Message,
    Score,
    GameOver,
    FlipHead,
    SwapHeads,
    MoveToTummy,
    UpdateLuckyStones,
    BurnCard,
    UpdateStackCount,
    OptionalPause,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
#[derive(Default)]
pub struct Change {
    #[serde(rename(serialize = "type", deserialize = "type"))]
    pub change_type: ChangeType,
    pub object_id: i32,
    pub dest: Location,
    pub startscore: i32,
    pub end_score: i32,
    pub offset: usize,
    pub player: usize,
    pub length: usize,
    pub highlight: bool,
    pub xout: bool,
    pub selected: bool,
    pub show_flip: bool,
    pub show_swap: bool,
    pub message: Option<String>,
    pub card: Option<Card>,
    pub head_card: Option<HeadCard>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct OtterGame {
    pub head_cards: [HeadCard; 3],
    pub tummy_cards: [Card; 3],
    pub piles: [Vec<Card>; 4],
    last_played_head_card_index: usize,
    last_played_pile_index: usize,
    pub state: State,
    selected_pile_offset: Option<usize>,
    selected_head_offset: Option<usize>,
    pub lucky_stones: i32,
    pub changes: Vec<Vec<Change>>,
    pub no_changes: bool,
    pub score: i32,
    pub winner: Option<bool>, // true = win, false = lose
    pub head_scenario: i32,
}

impl Default for OtterGame {
    fn default() -> Self {
        Self::new()
    }
}

impl OtterGame {
    pub fn new() -> Self {
        Self::new_with_options(None, None, false)
    }

    pub fn new_with_options(
        seed: Option<u64>,
        head_scenario_index: Option<usize>,
        practice: bool,
    ) -> Self {
        // If no parameters provided, generate a random seed
        let actual_seed = seed.unwrap_or_else(rand::random::<u64>);
        let mut rng = StdRng::seed_from_u64(actual_seed);

        // Validate head_scenario_index if provided
        if let Some(index) = head_scenario_index {
            if index >= 10 {
                panic!("head_scenario_index must be between 0 and 9");
            }
        }

        let mut tummy_deck = OtterGame::tummy_deck(actual_seed);

        let start_tummy_cards: [Card; 3] = tummy_deck
            .drain(..3)
            .collect::<Vec<_>>()
            .try_into()
            .expect("wrong length");

        let index = match head_scenario_index {
            Some(index) => index,
            None => rng.gen_range(0..=9) as usize,
        };

        let mut head_cards = OtterGame::head_scenarios()[index];
        head_cards.shuffle(&mut rng);

        if practice {
            tummy_deck.shuffle(&mut rand::thread_rng());
        }

        let mut game = OtterGame {
            head_cards,
            piles: [
                tummy_deck.drain(..15).collect::<Vec<_>>(),
                tummy_deck.drain(..15).collect::<Vec<_>>(),
                tummy_deck.drain(..16).collect::<Vec<_>>(),
                tummy_deck,
            ],
            head_scenario: index as i32,
            tummy_cards: start_tummy_cards,
            last_played_pile_index: 100, // intentionally invalid index - any pile can be played at the start
            last_played_head_card_index: 100, // intentionally invalid index - any head can be played to at the start
            state: State::SelectTummyOrHead,
            selected_head_offset: None,
            selected_pile_offset: None,
            lucky_stones: 4,
            changes: Vec::new(),
            no_changes: false,
            score: 0,
            winner: None,
        };

        let card_ids_to_flip: Vec<_> = game
            .head_cards
            .iter_mut()
            .filter_map(|card| {
                if rng.gen::<bool>() {
                    Some(card.id)
                } else {
                    None
                }
            })
            .collect();

        for card_id in &card_ids_to_flip {
            game.flip_head_card_animation(*card_id);
        }

        for card in game.head_cards.iter_mut() {
            if card_ids_to_flip.contains(&card.id) {
                card.flip();
            }
        }

        // Generate initial setup animation
        game.generate_setup_animation();
        game.generate_playable_animations();

        game
    }

    pub fn find_head_offset(&self, card_id: i32) -> Option<usize> {
        return self.head_cards.iter().position(|c| c.id == card_id);
    }

    pub fn find_pile_offset(&self, card_id: i32) -> Option<usize> {
        let offset = self.piles.iter().position(|p| {
            p.last()
                .unwrap_or(&Card {
                    id: -100,
                    ..Default::default()
                })
                .id
                == card_id
        });
        offset
    }

    pub fn apply_move(&mut self, card_id: i32) {
        if !self.get_moves().contains(&card_id) {
            panic!("invalid move");
        }

        self.changes.clear(); // Clear previous animations

        // Clear old plays out

        let changes = vec![Change {
            change_type: ChangeType::HidePlayable,
            object_id: -1,
            highlight: false,
            xout: false,
            ..Default::default()
        }];
        self.changes.push(changes);

        // Handle undo move
        if card_id == UNDO {
            self.selected_head_offset = None;
            self.selected_pile_offset = None;
            self.state = State::SelectTummyOrHead;
            self.generate_playable_animations();
            return;
        }

        match self.state {
            State::GameOverLose => panic!("moves can't be made when the game is over"),
            State::GameOverWin => panic!("moves can't be made when the game is over"),
            State::SelectTummyOrHead => {
                if card_id >= 100 {
                    self.selected_head_offset = self.find_head_offset(card_id);
                    self.selected_pile_offset = None;
                    self.state = State::SelectHead;
                } else {
                    self.selected_head_offset = None;
                    self.selected_pile_offset = self.find_pile_offset(card_id);
                    self.state = State::SelectTummy;
                }
            }
            State::SelectHead => {
                let first_head_card_offset = self.selected_head_offset.unwrap();
                let second_head_card_offset = self.find_head_offset(card_id).unwrap();
                let mut first_head_card = self.head_cards[first_head_card_offset];
                let second_head_card = self.head_cards[second_head_card_offset];

                if first_head_card.id == second_head_card.id {
                    first_head_card.flip();
                    self.head_cards[first_head_card_offset] = first_head_card;
                    self.flip_head_card_animation(first_head_card.id);
                } else {
                    self.head_cards
                        .swap(first_head_card_offset, second_head_card_offset);
                }

                self.generate_show_heads_animation();

                self.lucky_stones -= 1;
                self.generate_update_lucky_stones_animation();
                self.selected_head_offset = None;
                self.selected_pile_offset = None;
                self.state = State::SelectTummyOrHead;

                if self.check_end() {
                    return;
                }
            }
            State::SelectTummy => {
                let tummy_offset = self
                    .tummy_cards
                    .iter()
                    .position(|c| c.id == card_id)
                    .unwrap();
                let card = self.piles[self.selected_pile_offset.unwrap()]
                    .pop()
                    .unwrap();

                // Update stack counts after moving a card from pile
                self.generate_stack_count_updates();

                self.generate_move_to_tummy_animation(
                    card,
                    self.selected_pile_offset.unwrap(),
                    tummy_offset,
                );

                self.tummy_cards[tummy_offset] = card;
                self.last_played_head_card_index = tummy_offset;
                self.last_played_pile_index = self.selected_pile_offset.unwrap();
                self.selected_head_offset = None;
                self.selected_pile_offset = None;
                self.state = State::SelectTummyOrHead;

                if self.check_end() {
                    return;
                }
            }
        }

        self.generate_playable_animations();
    }

    fn check_end(&mut self) -> bool {
        if self.piles.iter().all(|p| p.is_empty()) {
            self.state = State::GameOverWin;
            self.winner = Some(true);
            self.generate_game_over_animation(true);
            return true;
        }
        if self.get_moves().is_empty() {
            // No moves
            self.state = State::GameOverLose;
            self.winner = Some(false);
            self.generate_game_over_animation(false);
            return true;
        }
        false
    }

    pub fn get_moves(&self) -> Vec<i32> {
        let mut moves = match self.state {
            State::SelectTummyOrHead => self.get_pile_or_head_moves(),
            State::SelectHead => self.head_cards.map(|c| c.id).to_vec(),
            State::SelectTummy => self.get_tummy_moves(),
            State::GameOverLose => vec![],
            State::GameOverWin => vec![],
        };

        // Add undo move when there's a selection
        if matches!(self.state, State::SelectHead | State::SelectTummy) {
            moves.push(UNDO);
        }

        moves
    }

    fn get_pile_or_head_moves(&self) -> Vec<i32> {
        let mut moves = if self.lucky_stones > 0 {
            self.head_cards.map(|c| c.id).to_vec()
        } else {
            vec![]
        };
        for (pile_index, pile) in self.piles.iter().enumerate() {
            if pile.is_empty() || pile_index == self.last_played_pile_index {
                continue;
            }

            let top_card = pile.last().unwrap();

            for (head_index, head_card) in self.head_cards.iter().enumerate() {
                if head_index == self.last_played_head_card_index {
                    continue;
                }

                let tummy_card = self.tummy_cards[head_index]; // tummy under head
                let other_cards = self
                    .tummy_cards
                    .iter()
                    .enumerate()
                    .filter_map(|(i, tummy_card)| {
                        if i != head_index {
                            Some(tummy_card)
                        } else {
                            None
                        }
                    })
                    .copied()
                    .collect::<Vec<_>>();

                if head_card
                    .front
                    .legal_play(top_card, tummy_card, other_cards)
                {
                    moves.push(top_card.id);
                    break; // We only need to know this top card is playable somewhere
                }
            }
        }
        moves
    }

    fn get_tummy_moves(&self) -> Vec<i32> {
        let selected_card = self.piles[self.selected_pile_offset.unwrap()]
            .last()
            .unwrap();
        let mut moves = vec![];
        for (index, head_card) in self.head_cards.iter().enumerate() {
            if index == self.last_played_head_card_index {
                continue;
            }
            let other_cards: Vec<Card> = self
                .tummy_cards
                .iter()
                .enumerate()
                .filter_map(|(i, &c)| if i != index { Some(c) } else { None })
                .collect();
            if head_card
                .front
                .legal_play(selected_card, self.tummy_cards[index], other_cards)
            {
                moves.push(self.tummy_cards[index].id);
            }
        }
        moves
    }

    pub fn head_deck(seed: u64) -> Vec<HeadCard> {
        let mut head_cards = [
            HeadCard {
                id: 100,
                front: HeadType::Higher,
                back: HeadType::Lower,
            },
            HeadCard {
                id: 101,
                front: HeadType::Near,
                back: HeadType::Far,
            },
            HeadCard {
                id: 102,
                front: HeadType::Odd,
                back: HeadType::Even,
            },
            HeadCard {
                id: 103,
                front: HeadType::Inside,
                back: HeadType::Outside,
            },
            HeadCard {
                id: 104,
                front: HeadType::Shallow,
                back: HeadType::Deep,
            },
        ];

        let mut rng = StdRng::seed_from_u64(seed);
        head_cards.shuffle(&mut rng);

        head_cards[..3].to_vec()
    }

    pub fn head_scenarios() -> [[HeadCard; 3]; 10] {
        let higher_lower = HeadCard {
            id: 100,
            front: HeadType::Higher,
            back: HeadType::Lower,
        };
        let near_far = HeadCard {
            id: 101,
            front: HeadType::Near,
            back: HeadType::Far,
        };
        let odd_even = HeadCard {
            id: 102,
            front: HeadType::Odd,
            back: HeadType::Even,
        };
        let inside_outside = HeadCard {
            id: 103,
            front: HeadType::Inside,
            back: HeadType::Outside,
        };
        let shallow_deep = HeadCard {
            id: 104,
            front: HeadType::Shallow,
            back: HeadType::Deep,
        };
        [
            [higher_lower, near_far, odd_even],
            [higher_lower, near_far, inside_outside],
            [higher_lower, near_far, shallow_deep],
            [higher_lower, odd_even, inside_outside],
            [higher_lower, odd_even, shallow_deep],
            [higher_lower, inside_outside, shallow_deep],
            [near_far, odd_even, inside_outside],
            [near_far, odd_even, shallow_deep],
            [near_far, inside_outside, shallow_deep],
            [odd_even, inside_outside, shallow_deep],
        ]
    }

    pub fn tummy_deck(seed: u64) -> Vec<Card> {
        let mut deck = Vec::new();
        let mut id = 0;

        for suit in all::<Suit>() {
            for value in 1..=13 {
                deck.push(Card { id, value, suit });
                id += 1;
            }
        }

        let mut rng = StdRng::seed_from_u64(seed);
        deck.shuffle(&mut rng);

        deck
    }

    // Animation generation methods
    fn generate_setup_animation(&mut self) {
        if self.no_changes {
            return;
        }

        let mut setup_changes = Vec::new();

        // Show initial tummy cards
        for (i, card) in self.tummy_cards.iter().enumerate() {
            setup_changes.push(Change {
                change_type: ChangeType::Deal,
                object_id: card.id,
                dest: Location::TummyCards,
                offset: i,
                player: 0,
                length: 3,
                card: Some(*card),
                ..Default::default()
            });
        }

        // Show head cards
        for (i, head_card) in self.head_cards.iter().enumerate() {
            setup_changes.push(Change {
                change_type: ChangeType::Deal,
                object_id: head_card.id,
                dest: Location::HeadCards,
                offset: i,
                player: 0,
                length: 3,
                head_card: Some(*head_card),
                ..Default::default()
            });
        }

        // Show all pile cards (deal all cards to their pile positions)
        for (pile_idx, pile) in self.piles.iter().enumerate() {
            for card in pile.iter() {
                setup_changes.push(Change {
                    change_type: ChangeType::Deal,
                    object_id: card.id,
                    dest: Location::Piles,
                    offset: pile_idx,
                    player: 0,
                    length: pile.len(),
                    card: Some(*card),
                    ..Default::default()
                });
            }
        }

        // Show lucky stones
        setup_changes.push(Change {
            change_type: ChangeType::UpdateLuckyStones,
            object_id: -1,
            dest: Location::LuckyStones,
            length: self.lucky_stones as usize,
            ..Default::default()
        });

        self.changes.push(setup_changes);

        // Update stack counts
        self.generate_stack_count_updates();
    }

    fn animate_top_stack(&mut self) {
        if self.no_changes {
            return;
        }

        // We don't know the new card at the top of the deck until after the played card is moved
        if self.changes.is_empty() {
            self.changes.push(vec![]);
        }

        for pile in self.piles.iter() {
            if let Some(card) = pile.last() {
                self.changes[0].push(Change {
                    change_type: ChangeType::ShowPlayable,
                    object_id: card.id,
                    dest: Location::Piles,
                    highlight: false,
                    ..Default::default()
                });
            }
        }
    }

    fn generate_playable_animations(&mut self) {
        if self.no_changes {
            return;
        }

        self.animate_top_stack();

        let mut changes = Vec::new();

        if let Some(offset) = self.selected_pile_offset {
            changes.push(Change {
                change_type: ChangeType::ShowPlayable,
                object_id: self.piles[offset].last().unwrap().id,
                selected: true,
                ..Default::default()
            });
        }

        if let Some(offset) = self.selected_head_offset {
            changes.push(Change {
                change_type: ChangeType::ShowPlayable,
                object_id: self.head_cards[offset].id,
                selected: true,
                show_flip: true,
                ..Default::default()
            });
        }

        for action in self.get_moves() {
            let is_head_card = action >= 100;
            if let Some(selected_head_offset) = self.selected_head_offset {
                if self.head_cards[selected_head_offset].id == action {
                    continue;
                }
            }

            changes.push(Change {
                change_type: ChangeType::ShowPlayable,
                object_id: action,
                highlight: true,
                show_swap: self.state == State::SelectHead && is_head_card,
                ..Default::default()
            });
        }

        // Cross out last played pile
        if let Some(pile) = self.piles.get(self.last_played_pile_index) {
            if let Some(card) = pile.last() {
                changes.push(Change {
                    change_type: ChangeType::ShowPlayable,
                    object_id: card.id,
                    highlight: false,
                    xout: true,
                    ..Default::default()
                });
            }
        }

        // Cross out last played head
        if let Some(card) = self.tummy_cards.get(self.last_played_head_card_index) {
            changes.push(Change {
                change_type: ChangeType::ShowPlayable,
                object_id: card.id,
                highlight: false,
                xout: true,
                ..Default::default()
            });
        }

        self.changes.push(changes);
    }

    fn flip_head_card_animation(&mut self, card_id: i32) {
        if self.no_changes {
            return;
        }

        let changes = vec![Change {
            change_type: ChangeType::FlipHead,
            object_id: card_id,
            dest: Location::HeadCards,
            player: 0,
            ..Default::default()
        }];

        self.changes.push(changes);
    }

    fn generate_show_heads_animation(&mut self) {
        if self.no_changes {
            return;
        }

        let mut changes = Vec::new();

        for (idx, card) in self.head_cards.iter().enumerate() {
            changes.push(Change {
                change_type: ChangeType::Deal,
                object_id: card.id,
                dest: Location::HeadCards,
                offset: idx,
                player: 0,
                length: 3,
                ..Default::default()
            })
        }

        self.changes.push(changes);
    }

    fn generate_move_to_tummy_animation(&mut self, card: Card, _pile_idx: usize, tummy_idx: usize) {
        if self.no_changes {
            return;
        }

        let changes = vec![Change {
            change_type: ChangeType::MoveToTummy,
            object_id: card.id,
            dest: Location::TummyCards,
            offset: tummy_idx,
            card: Some(card),
            ..Default::default()
        }];
        self.changes.push(changes);
    }

    fn generate_update_lucky_stones_animation(&mut self) {
        if self.no_changes {
            return;
        }

        if self.changes.is_empty() {
            self.changes.push(vec![]);
        }

        let offset = self.changes.len() - 1;
        self.changes[offset].push(Change {
            change_type: ChangeType::UpdateLuckyStones,
            object_id: -1,
            dest: Location::LuckyStones,
            length: self.lucky_stones as usize,
            ..Default::default()
        });
    }

    fn generate_game_over_animation(&mut self, won: bool) {
        if self.no_changes {
            return;
        }

        self.generate_playable_animations();

        let message = if won {
            "You Win! All piles cleared!".to_string()
        } else {
            "Game Over! No more valid moves.".to_string()
        };

        let score: i32 = self.piles.iter().map(|pile| pile.len()).sum::<usize>() as i32;

        let changes = vec![
            Change {
                change_type: ChangeType::Message,
                object_id: -1,
                dest: Location::Message,
                message: Some(message),
                ..Default::default()
            },
            Change {
                change_type: ChangeType::OptionalPause,
                object_id: -1,
                dest: Location::Score,
                ..Default::default()
            },
            Change {
                change_type: ChangeType::GameOver,
                object_id: -1,
                dest: Location::Score,
                end_score: score,
                ..Default::default()
            },
        ];
        self.changes.push(changes);
    }

    fn generate_stack_count_updates(&mut self) {
        if self.no_changes {
            return;
        }

        let mut stack_changes = Vec::new();

        // Update pile stack counts
        for (pile_index, pile) in self.piles.iter().enumerate() {
            stack_changes.push(Change {
                change_type: ChangeType::UpdateStackCount,
                object_id: pile_index as i32,
                dest: Location::Piles,
                offset: pile_index,
                length: pile.len(),
                end_score: pile.len() as i32,
                ..Default::default()
            });
        }

        if !stack_changes.is_empty() {
            self.changes.push(stack_changes);
        }
    }
}

// State as seen by the player in a room: everything but the order of the piles
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerView {
    pub state: State,
    // Each head shows its front rule; flipping it shows the back
    pub head_cards: [HeadCard; 3],
    // The card under each head
    pub tummy_cards: [Card; 3],
    pub pile_tops: [Option<Card>; 4],
    pub pile_sizes: [usize; 4],
    pub lucky_stones: i32,
    pub selected_head_offset: Option<usize>,
    pub selected_pile_offset: Option<usize>,
    // The last pile and head played to can't be used on the next move
    pub last_played_pile_index: Option<usize>,
    pub last_played_head_card_index: Option<usize>,
    pub won: Option<bool>,
    pub legal_moves: Vec<i32>,
}

impl OtterGame {
    pub fn view_for(&self) -> PlayerView {
        PlayerView {
            state: self.state,
            head_cards: self.head_cards,
            tummy_cards: self.tummy_cards,
            pile_tops: [0, 1, 2, 3].map(|p| self.piles[p].last().copied()),
            pile_sizes: [0, 1, 2, 3].map(|p| self.piles[p].len()),
            lucky_stones: self.lucky_stones,
            selected_head_offset: self.selected_head_offset,
            selected_pile_offset: self.selected_pile_offset,
            last_played_pile_index: Some(self.last_played_pile_index).filter(|i| *i < 4),
            last_played_head_card_index: Some(self.last_played_head_card_index).filter(|i| *i < 3),
            won: self.winner,
            legal_moves: self.get_moves(),
        }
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

impl RoomGame for OtterGame {
    const ID: &'static str = "otter";
    const NAME: &'static str = "Otter";
    const PLAYER_COUNTS: &'static [usize] = &[1];

    type View = PlayerView;

    fn new_room(_num_players: usize, _human_players: Vec<usize>) -> Self {
        let mut game = Self::new();
        game.no_changes = true;
        game.changes = vec![];
        game
    }

    fn num_players(&self) -> usize {
        1
    }

    fn room_status(&self) -> RoomStatus {
        RoomStatus {
            current_player: 0,
            game_over: self.winner.is_some(),
            // A solo game: the one seat is always the host
            current_is_human: true,
            trick_count: 0,
        }
    }

    fn player_view(&self, _player: usize) -> PlayerView {
        self.view_for()
    }

    fn table(&self, _player: usize) -> Table {
        let piles: Vec<TableCard> = self
            .piles
            .iter()
            .filter_map(|p| p.last())
            .map(|c| c.table_card())
            .collect();
        let head = |i: usize| -> String {
            format!(
                "{} (flips to {})",
                self.head_cards[i].front.name(),
                self.head_cards[i].back.name()
            )
        };
        let legal_moves = self
            .get_moves()
            .into_iter()
            .map(|action| {
                let head_offset = self.find_head_offset(action);
                let tummy_offset = self.tummy_cards.iter().position(|c| c.id == action);
                match (self.state, head_offset, tummy_offset) {
                    (_, _, _) if action == UNDO => TableMove::new(action, "Undo"),
                    (State::SelectHead, Some(i), _) if Some(i) == self.selected_head_offset => {
                        TableMove::new(action, format!("Flip head {}", i + 1))
                    }
                    (State::SelectHead, Some(i), _) => {
                        TableMove::new(action, format!("Swap with head {} ({})", i + 1, head(i)))
                    }
                    (_, Some(i), _) => TableMove::new(
                        action,
                        format!("Use a lucky stone on head {} ({})", i + 1, head(i)),
                    ),
                    (State::SelectTummy, _, Some(i)) => TableMove::new(
                        action,
                        format!(
                            "Feed head {} ({}), replacing {}",
                            i + 1,
                            self.head_cards[i].front.name(),
                            self.tummy_cards[i].table_card().label
                        ),
                    ),
                    _ => TableMove::card(action, &piles),
                }
            })
            .collect();
        let heads: Vec<String> = (0..3)
            .map(|i| {
                format!(
                    "{}. {} eating {}",
                    i + 1,
                    head(i),
                    self.tummy_cards[i].table_card().label
                )
            })
            .collect();
        let action = match self.state {
            State::SelectTummyOrHead => {
                "Pick a pile's top card to feed an otter, or a head to swap or flip"
            }
            State::SelectTummy => "Pick the otter to feed",
            State::SelectHead => "Pick a head to swap with, or the same head to flip it",
            State::GameOverWin => "You fed every card. You win!",
            State::GameOverLose => "No moves left. You lose.",
        };
        let cards_left: usize = self.piles.iter().map(|p| p.len()).sum();
        Table {
            current_player: 0,
            game_over: self.winner.is_some(),
            winners: if self.winner == Some(true) {
                vec![0]
            } else {
                vec![]
            },
            prompt: format!(
                "{}. Otters: {}. Lucky stones: {}. Cards left: {}",
                action,
                heads.join("; "),
                self.lucky_stones,
                cards_left
            ),
            // The pile tops are the cards to play
            hand: piles,
            trick: vec![None],
            last_trick: None,
            scores: vec![cards_left as i32],
            legal_moves,
        }
    }

    fn try_room_move(&mut self, _player: usize, action: i32) -> Result<(), String> {
        if self.winner.is_some() {
            return Err("game is over".to_string());
        }
        if !self.get_moves().contains(&action) {
            return Err(format!("invalid move: {}", action));
        }
        self.apply_move(action);
        self.changes = vec![];
        Ok(())
    }

    // Otter has no AI (it is a solo game); never called by rooms
    fn ai_move(&self, _iterations: usize, _threads: usize) -> i32 {
        let moves = self.get_moves();
        moves[rand::thread_rng().gen_range(0..moves.len())]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_card(id: i32, value: i32, suit: Suit) -> Card {
        Card { id, value, suit }
    }

    fn make_head_card(id: i32, front: HeadType, back: HeadType) -> HeadCard {
        HeadCard { id, front, back }
    }

    #[test]
    fn test_legal_play_higher() {
        let top_card = make_card(1, 5, Suit::Clawson);
        let tummy_card = make_card(2, 3, Suit::Clawson);
        let head = HeadType::Higher;
        let legal = head.legal_play(
            &top_card,
            tummy_card,
            vec![
                make_card(3, 4, Suit::Clawson),
                make_card(4, 2, Suit::Clawson),
            ],
        );
        assert!(legal);
    }

    #[test]
    fn test_legal_play_odd_even() {
        let odd = HeadType::Odd;
        let even = HeadType::Even;
        let card = make_card(1, 7, Suit::Finstin);
        assert!(odd.legal_play(&card, card, vec![]));
        assert!(!even.legal_play(&card, card, vec![]));
    }

    #[test]
    fn test_deep_shallow_split() {
        let deep = HeadType::Deep;
        let shallow = HeadType::Shallow;
        let top = make_card(1, 10, Suit::Todd);
        let o1 = make_card(2, 6, Suit::Todd);
        let o2 = make_card(3, 6, Suit::Todd);
        assert!(deep.legal_play(&top, o1, vec![o1, o2]));
        assert!(!shallow.legal_play(&top, o1, vec![o1, o2]));
    }

    #[test]
    fn test_near_far_logic() {
        let current = make_card(1, 5, Suit::Finstin);
        let near = HeadType::Near;
        let far = HeadType::Far;
        assert!(near.legal_play(&make_card(2, 4, Suit::Todd), current, vec![]));
        assert!(!near.legal_play(&make_card(2, 8, Suit::Todd), current, vec![]));
        assert!(far.legal_play(&make_card(2, 8, Suit::Todd), current, vec![]));
    }

    #[test]
    fn test_new_game_inits_properly() {
        let game = OtterGame::new();
        assert_eq!(game.head_cards.len(), 3);
        assert_eq!(game.tummy_cards.len(), 3);
        assert_eq!(game.piles.len(), 4);
        assert_eq!(game.lucky_stones, 4);
        assert_eq!(game.state, State::SelectTummyOrHead);
    }

    #[test]
    fn test_head_flip_changes_front_and_back() {
        let mut card = HeadCard {
            id: 200,
            front: HeadType::Odd,
            back: HeadType::Even,
        };
        card.flip();
        assert_eq!(card.front, HeadType::Even);
        assert_eq!(card.back, HeadType::Odd);
    }

    #[test]
    fn test_apply_head_swap_or_flip() {
        let mut game = OtterGame::new();
        let h0 = game.head_cards[0].id;
        game.apply_move(h0); // select head
        game.apply_move(h0); // flip head (same head clicked)
        assert_eq!(game.state, State::SelectTummyOrHead);
        assert_eq!(game.lucky_stones, 3);
    }

    #[test]
    fn test_game_over_when_no_moves_and_piles_empty() {
        let mut game = OtterGame::new();
        game.piles.iter_mut().for_each(|pile| pile.clear());
        game.lucky_stones = 0;
        game.check_end();
        assert_eq!(game.state, State::GameOverWin);
    }

    #[test]
    fn test_game_over_when_no_moves_but_piles_not_empty() {
        let mut game = OtterGame::new();
        game.piles[0] = vec![make_card(99, 13, Suit::Todd)];
        game.piles[1] = vec![];
        game.piles[2] = vec![];
        game.piles[3] = vec![];
        game.tummy_cards = [make_card(1, 1, Suit::Todd); 3];
        game.head_cards = [
            make_head_card(100, HeadType::Lower, HeadType::Higher),
            make_head_card(101, HeadType::Lower, HeadType::Higher),
            make_head_card(102, HeadType::Lower, HeadType::Higher),
        ];
        game.lucky_stones = 0;
        game.check_end();
        assert_eq!(game.state, State::GameOverLose);
    }

    #[test]
    fn test_get_tummy_moves() {
        let mut game = OtterGame::new();

        // Manually set the state to SelectTummy and configure tummy/head/pile data
        game.state = State::SelectTummy;
        game.selected_pile_offset = Some(0);
        game.last_played_head_card_index = 2; // Ignore this index for playability

        // Setup pile: top card = 10
        game.piles[0] = vec![make_card(99, 10, Suit::Todd)];

        // Tummy cards under each head
        game.tummy_cards = [
            make_card(1, 5, Suit::Todd),  // not valid for Lower
            make_card(2, 12, Suit::Todd), // valid for Lower
            make_card(3, 11, Suit::Todd), // should be ignored
        ];

        // Matching head cards
        game.head_cards = [
            make_head_card(100, HeadType::Lower, HeadType::Higher), // 5 < 10 → valid
            make_head_card(101, HeadType::Lower, HeadType::Higher), // 12 > 10 → not valid
            make_head_card(102, HeadType::Lower, HeadType::Higher), // ignored due to last_played_head_card_index
        ];

        let tummy_moves = game.get_moves();
        assert_eq!(tummy_moves, vec![2, -2]); // Card 2 is legal play, plus undo option
    }
}
