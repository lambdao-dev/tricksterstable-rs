/*
Game: Kaibosh
A Euchre variant where players bid to name trump
See rules/kaibosh.md for game rules
*/

use ismcts::IsmctsHandler;
use rand::{seq::SliceRandom, thread_rng};
use serde::{Deserialize, Serialize};
use std::{
    cmp::min,
    collections::{HashMap, HashSet},
};

use crate::room::{LastTrick, RoomGame, RoomStatus, Table, TableCard, TableMove};
use crate::utils::shuffle_and_divide_matching_cards;

const KAIBOSH: i32 = 12;
const JACK: i32 = 11;
const MISDEAL: i32 = 100; // high so it can be "bid" anytime
const PASS: i32 = -1; // low so it never wins the bidding

// Define the card, player, and game state structures based on Kaibosh rules

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Suit {
    Hearts,
    Diamonds,
    Clubs,
    Spades,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Card {
    pub value: i32,
    pub suit: Suit,
    pub id: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct KaiboshGame {
    pub hands: [Vec<Card>; 4],
    pub bidder: Option<usize>, // player that bid
    pub high_bid: Option<i32>, // bid made by the bidder
    pub dealer: usize,
    pub current_player: usize,
    pub current_trick: [Option<Card>; 4],
    pub tricks_taken: [i32; 2], // tracked per team
    pub trump: Option<Suit>,
    pub lead_card: Option<Card>,
    pub state: GameState,
    pub bids: [Option<i32>; 4],
    pub voids: [HashSet<Suit>; 4], // voids revealed during play (used for hidden information state determization)
    pub scores: [i32; 2],          // team scores
    pub scores_this_hand: [i32; 2], // team scores for current hand (used during search)
    pub score_threshold: i32,
    // Team that won (0: players 0 and 2, 1: players 1 and 3)
    #[serde(default)]
    pub winner: Option<usize>,
    // Hands scored so far (redeals don't count)
    #[serde(default)]
    pub hands_played: usize,
    // The game also ends after this many hands, when a team is ahead
    #[serde(default)]
    pub max_hands: Option<usize>,
    // Seats played by humans in a multiplayer room
    #[serde(default)]
    pub human_players: Vec<usize>,
    // Tricks completed this game
    #[serde(default)]
    pub trick_count: usize,
    // The last completed trick and who won it
    #[serde(default)]
    pub last_trick: Option<([Option<Card>; 4], usize)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum GameState {
    #[default]
    Bidding,
    NameTrump,
    Play,
}

impl KaiboshGame {
    pub fn new() -> Self {
        let mut game = Self {
            ..Default::default()
        };
        game.new_hand();
        // always let human bid first
        game.current_player = 0;
        game.dealer = 3;
        // TODO: make this configurable for humans playing the game
        game.score_threshold = 25;
        game
    }

    fn new_hand(&mut self) {
        // reset bidder
        self.bidder = None;
        // reset bid
        self.high_bid = None;
        // deal goes counter clockwise around the table
        self.dealer = (self.dealer + 1) % 4;
        // deal out cards
        self.hands = Self::deal();
        // player to the left of the dealer leads
        self.current_player = (self.dealer + 1) % 4;
        // reset trump
        self.trump = None;
        // reset lead card
        self.lead_card = None;
        // start state is bidding
        self.state = GameState::Bidding;
        // reset bids
        self.bids = [None; 4];
        // clean up trick
        self.current_trick = [None; 4];
        // no longer know which voids a player has revealed
        self.voids = [
            HashSet::new(),
            HashSet::new(),
            HashSet::new(),
            HashSet::new(),
        ];
        self.tricks_taken = [0, 0];
        self.scores_this_hand = [0, 0];
    }

    fn deal() -> [Vec<Card>; 4] {
        let mut deck = Self::create_deck();
        let mut rng = rand::thread_rng();
        let mut hands: [Vec<Card>; 4] = [vec![], vec![], vec![], vec![]];
        deck.shuffle(&mut rng);

        for _ in 0..6 {
            for hand in &mut hands {
                hand.push(deck.pop().expect("The deck should have enough cards"));
            }
        }

        assert!(deck.is_empty(), "deck should be all dealt");

        hands
    }

    pub fn name_trump(&mut self, trump: i32) {
        let suit = match trump {
            0 => Suit::Clubs,
            1 => Suit::Diamonds,
            2 => Suit::Hearts,
            3 => Suit::Spades,
            _ => panic!("Invalid trump suit"),
        };
        self.trump = Some(suit);
        if self.high_bid != Some(KAIBOSH) {
            // current player stays when kaibosh is bid
            self.current_player = (self.dealer + 1) % 4;
        }
        self.state = GameState::Play;
    }

    pub fn play_card(&mut self, id: i32) {
        let card = *self.hands[self.current_player]
            .iter()
            .find(|c| c.id == id)
            .expect("Card not found in player's hand");
        // Handle playing a card
        if self.lead_card.is_none() {
            self.lead_card = Some(card);
        }
        self.hands[self.current_player].retain(|c: &Card| *c != card);
        let lead_suit = self.suit_of(&self.lead_card.unwrap());
        if self.suit_of(&card) != lead_suit {
            // if the player didn't follow suit then they have revealed a void
            // which is used when determining which cards a player might have
            // during simulations
            self.voids[self.current_player].insert(lead_suit);
        }
        self.current_trick[self.current_player] = Some(card);
        self.current_player = (self.current_player + 1) % 4;
        if self.high_bid == Some(KAIBOSH) && self.current_player == (self.bidder.unwrap() + 2) % 4 {
            // skip partner during loners
            self.current_player = (self.current_player + 1) % 4;
        }
        // TODO - animate trick to table
        self.check_trick_and_hand_end()
    }

    // The suit a card counts as: the left bower belongs to the trump suit
    pub fn suit_of(&self, card: &Card) -> Suit {
        match self.trump {
            Some(trump) if card.value == JACK && same_color(trump, card.suit) => trump,
            _ => card.suit,
        }
    }

    fn check_trick_and_hand_end(&mut self) {
        let card_count = if self.bids.contains(&Some(KAIBOSH)) {
            3
        } else {
            4
        };
        if self
            .current_trick
            .iter()
            .filter(|&card| card.is_some())
            .count()
            == card_count
        {
            // trick is over

            let trick_winner = get_winner(
                self.suit_of(&self.lead_card.unwrap()),
                self.trump.unwrap(),
                &self.current_trick,
            );
            self.trick_count += 1;
            self.last_trick = Some((self.current_trick, trick_winner));
            self.current_trick = [None; 4];
            self.lead_card = None;
            self.tricks_taken[trick_winner % 2] += 1;
            // TODO: animate trick to winner
            // winner of the trick leads
            self.current_player = trick_winner;
            // check if hand is over
            if self.hands.iter().filter(|hand| hand.is_empty()).count() >= 3 {
                self.calculate_scores();
                self.hands_played += 1;
                // check for end of game
                if self.game_over() {
                    self.winner = Some(if self.scores[0] > self.scores[1] {
                        0
                    } else {
                        1
                    });
                    return;
                }
                // Prepare for a new hand if the game continues
                // TODO: animate shuffle
                self.new_hand();
            }
        }
    }

    // A team reached the threshold, or the last hand was played, and a team
    // is ahead (a tie plays another hand)
    fn game_over(&self) -> bool {
        let last_hand = self.max_hands.map_or(false, |max| self.hands_played >= max);
        (last_hand
            || self
                .scores
                .iter()
                .any(|&score| score >= self.score_threshold))
            && self.scores[0] != self.scores[1]
    }

    fn check_for_misdeal(&self, player: usize) -> bool {
        let hand = &self.hands[player];
        let nines_count = hand.iter().filter(|&card| card.value == 9).count();
        let tens_count = hand.iter().filter(|&card| card.value == 10).count();
        nines_count == 4 || (nines_count == 3 && tens_count >= 2)
    }

    fn bid(&mut self, bid: Option<i32>) {
        // None is a pass too
        let value = bid.unwrap_or(PASS);
        if value != PASS && value <= self.bids.iter().filter_map(|&b| b).max().unwrap_or(0) {
            panic!("bid must increase");
        }
        let bid = Some(value);

        self.bids[self.current_player] = bid;
        if bid == Some(KAIBOSH) {
            self.high_bid = Some(KAIBOSH);
            self.bidder = Some(self.current_player);
            // player names trump and then leads immediately
            self.state = GameState::NameTrump;
            return;
        }

        if bid == Some(MISDEAL) {
            // redeal - dealer moves to the next player - no score
            // TODO: animation or dialog informing of the misdeal
            self.new_hand();
            return;
        }

        self.current_player = (self.current_player + 1) % 4;
        if self.bids[self.current_player].is_some() {
            // everyone bid
            if self.bids.iter().all(|&b| b == Some(PASS)) {
                // nobody bid: the deal moves on
                self.new_hand();
                return;
            }
            let bidder = self
                .bids
                .iter()
                .enumerate()
                .max_by_key(|&(_, &bid)| bid.unwrap_or(0))
                .map(|(i, _)| i)
                .unwrap();
            self.bidder = Some(bidder);
            self.high_bid = self.bids[bidder];
            self.current_player = bidder;
            self.state = GameState::NameTrump;
        }
    }

    pub fn bidding_options(self: &KaiboshGame) -> Vec<i32> {
        let max_bid = self.bids.iter().filter_map(|&b| b).max().unwrap_or(0);
        let mut bids: Vec<i32> = (1..=6).collect();
        if self.check_for_misdeal(self.current_player) {
            bids.push(MISDEAL);
        }
        bids.push(KAIBOSH);
        bids.retain(|bid| *bid > max_bid);
        bids.push(PASS);
        bids
    }

    fn play_options(&self) -> Vec<i32> {
        let actions: Vec<i32>;
        if let Some(lead_card) = self.lead_card {
            let lead_suit = self.suit_of(&lead_card);
            actions = self.hands[self.current_player]
                .iter()
                .filter(|c| self.suit_of(c) == lead_suit)
                .map(|c| c.id)
                .collect();
            if !actions.is_empty() {
                return actions;
            }
        }

        let actions: Vec<i32> = self.hands[self.current_player]
            .iter()
            .map(|c| c.id)
            .collect();
        actions
    }

    pub fn get_moves(&self) -> Vec<i32> {
        match self.state {
            GameState::Bidding => self.bidding_options(),
            GameState::NameTrump => (0..=3).collect::<Vec<i32>>(),
            GameState::Play => self.play_options(),
        }
    }

    pub fn apply_move(&mut self, mov: Option<i32>) {
        // reset only after a move is made in the next round
        // so the tree search can see the result
        self.scores_this_hand = [0, 0];
        match self.state {
            GameState::Bidding => self.bid(mov),
            GameState::NameTrump => self.name_trump(mov.unwrap()),
            GameState::Play => self.play_card(mov.unwrap()),
        }
    }

    pub fn made_it(&self, trick_count: i32, bid: i32) -> bool {
        if bid == KAIBOSH {
            trick_count == 6
        } else {
            trick_count >= bid
        }
    }

    pub fn points_for_bid(&self, trick_count: i32, bid: i32) -> i32 {
        let made_it = self.made_it(trick_count, bid);
        if bid == KAIBOSH {
            if made_it {
                12
            } else {
                -12
            }
        } else if made_it {
            trick_count
        } else {
            -bid
        }
    }

    pub fn calculate_scores(&mut self) {
        let bidder = self
            .bids
            .iter()
            .enumerate()
            .max_by_key(|&(_, &bid)| bid.unwrap_or(0))
            .map(|(i, _)| i)
            .unwrap();
        let bidding_team = bidder % 2;
        let defending_team = (bidder + 1) % 2;

        let bid = self.bids[bidder].unwrap();
        let tricks_taken_by_bidding_team = self.tricks_taken[bidding_team];
        self.scores[bidding_team] += self.points_for_bid(tricks_taken_by_bidding_team, bid);
        self.scores_this_hand[bidding_team] +=
            self.points_for_bid(tricks_taken_by_bidding_team, bid);
        let tricks_taken_by_defender = self.tricks_taken[defending_team];
        // Defending team scores all tricks taken if the bidder did not make their bid
        if !self.made_it(tricks_taken_by_bidding_team, bid) {
            self.scores[defending_team] += tricks_taken_by_defender;
            self.scores_this_hand[defending_team] += tricks_taken_by_defender;
        }
    }

    fn create_deck() -> Vec<Card> {
        let mut id: i32 = 0;
        let mut deck = Vec::new();
        for suit in &[Suit::Hearts, Suit::Diamonds, Suit::Clubs, Suit::Spades] {
            for value in 9..=14 {
                deck.push(Card {
                    value,
                    suit: *suit,
                    id,
                });
                id += 1;
            }
        }
        deck
    }
}

#[allow(dead_code)]
fn bid_to_string(bid: i32) -> String {
    match bid {
        KAIBOSH => "kaibosh".to_string(),
        _ => bid.to_string(),
    }
}

pub fn get_winner(lead_suit: Suit, trump_suit: Suit, trick: &[Option<Card>; 4]) -> usize {
    let mut card_id_to_player: HashMap<i32, usize> = HashMap::new();
    for (index, card_option) in trick.iter().enumerate() {
        if let Some(card) = card_option {
            card_id_to_player.insert(card.id, index);
        }
    }
    let mut cards: Vec<Card> = trick.iter().filter_map(|&c| c).collect();
    cards.sort_by_key(|c| std::cmp::Reverse(value_for_card(lead_suit, trump_suit, c)));
    *card_id_to_player
        .get(&cards.first().expect("there should be a winning card").id)
        .expect("cards_to_player missing card")
}

pub fn same_color(suita: Suit, suitb: Suit) -> bool {
    suita == Suit::Diamonds && suitb == Suit::Hearts
        || suita == Suit::Hearts && suitb == Suit::Diamonds
        || suita == Suit::Clubs && suitb == Suit::Spades
        || suita == Suit::Spades && suitb == Suit::Clubs
}

pub fn value_for_card(lead_suit: Suit, trump_suit: Suit, c: &Card) -> i32 {
    // jack of trump is the strongest card (right bower)
    if c.suit == trump_suit && c.value == JACK {
        return 1000;
    }
    // jack of same color suit as trump is the second strongest card (left bower)
    if same_color(trump_suit, c.suit) && c.value == JACK {
        return 500;
    }
    if c.suit == trump_suit {
        return c.value + 200;
    }
    if c.suit == lead_suit {
        return c.value + 100;
    }
    c.value
}

impl ismcts::Game for KaiboshGame {
    type Move = i32;
    type PlayerTag = i32;
    type MoveList = Vec<i32>;

    fn randomize_determination(&mut self, _observer: Self::PlayerTag) {
        let rng = &mut thread_rng();
        // Only the trump suit is read while hands are shuffled
        let game = KaiboshGame {
            trump: self.trump,
            ..Default::default()
        };

        for p1 in 0..4 {
            for p2 in 0..4 {
                if p1 == self.current_player() || p2 == self.current_player() || p1 == p2 {
                    continue;
                }

                let mut combined_voids: HashSet<Suit> =
                    HashSet::from_iter(self.voids[p1 as usize].iter().cloned());
                combined_voids.extend(self.voids[p2 as usize].iter());

                let mut new_hands = vec![
                    self.hands[p1 as usize].clone(),
                    self.hands[p2 as usize].clone(),
                ];

                // allow swapping of any cards that are not in the combined void set
                shuffle_and_divide_matching_cards(
                    |c: &Card| !combined_voids.contains(&game.suit_of(c)),
                    &mut new_hands,
                    rng,
                );

                self.hands[p1 as usize] = new_hands[0].clone();
                self.hands[p2 as usize] = new_hands[1].clone();
            }
        }
    }

    fn current_player(&self) -> Self::PlayerTag {
        self.current_player as i32
    }

    fn next_player(&self) -> Self::PlayerTag {
        (self.current_player as i32 + 1) % 4
    }

    fn available_moves(&self) -> Self::MoveList {
        self.get_moves()
    }

    fn make_move(&mut self, mov: &Self::Move) {
        self.apply_move(Some(*mov));
    }

    fn result(&self, player: Self::PlayerTag) -> Option<f64> {
        let hand_over = self.scores_this_hand.iter().any(|&score| score != 0);
        if !hand_over {
            None
        } else {
            let mut score = self.scores_this_hand[player as usize % 2];
            if score <= 0 {
                // Capping the score at -6
                score = min(-6, score);
                let normalized_score = (score.abs() as f64) / 6.0;
                // Normalizing the score to 0 - .2
                Some(0.2 * (1.0 - normalized_score))
            } else {
                let score = score as f64 / 6.0;
                Some(0.2 + (0.8 * score))
            }
        }
    }
}

// State as seen by one player in a multiplayer room
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerView {
    pub player: usize,
    pub state: GameState,
    pub current_player: usize,
    pub dealer: usize,
    // Only this player's hand is visible
    pub hand: Vec<Card>,
    pub hand_sizes: [usize; 4],
    // -1 is a pass, 12 a kaibosh
    pub bids: [Option<i32>; 4],
    pub bidder: Option<usize>,
    pub high_bid: Option<i32>,
    pub trump: Option<Suit>,
    pub lead_suit: Option<Suit>,
    // The bidder's partner during a kaibosh (they don't play)
    pub sitting_out: Option<usize>,
    pub current_trick: [Option<Card>; 4],
    pub last_trick: Option<([Option<Card>; 4], usize)>,
    // Per team: seats 0 and 2 are team 0, seats 1 and 3 team 1
    pub tricks_taken: [i32; 2],
    pub scores: [i32; 2],
    pub score_threshold: i32,
    pub hands_played: usize,
    pub max_hands: Option<usize>,
    pub winner: Option<usize>,
    pub trick_count: usize,
    // Empty unless this player can move now
    pub legal_moves: Vec<i32>,
}

impl KaiboshGame {
    pub fn view_for(&self, player: usize) -> PlayerView {
        let mut hand = self.hands[player].clone();
        hand.sort_by_key(|c| (self.suit_of(c) as usize, c.value));
        let mine = self.winner.is_none() && player == self.current_player;
        PlayerView {
            player,
            state: self.state,
            current_player: self.current_player,
            dealer: self.dealer,
            hand,
            hand_sizes: [0, 1, 2, 3].map(|p| self.hands[p].len()),
            bids: self.bids,
            bidder: self.bidder,
            high_bid: self.high_bid,
            trump: self.trump,
            lead_suit: self.lead_card.map(|c| self.suit_of(&c)),
            sitting_out: self.sitting_out(),
            current_trick: self.current_trick,
            last_trick: self.last_trick,
            tricks_taken: self.tricks_taken,
            scores: self.scores,
            score_threshold: self.score_threshold,
            hands_played: self.hands_played,
            max_hands: self.max_hands,
            winner: self.winner,
            trick_count: self.trick_count,
            legal_moves: if mine { self.get_moves() } else { vec![] },
        }
    }

    fn sitting_out(&self) -> Option<usize> {
        match (self.state, self.high_bid, self.bidder) {
            (GameState::Play, Some(KAIBOSH), Some(bidder)) => Some((bidder + 2) % 4),
            _ => None,
        }
    }
}

fn bid_label(bid: i32) -> String {
    match bid {
        PASS => "pass".to_string(),
        KAIBOSH => "kaibosh".to_string(),
        MISDEAL => "misdeal".to_string(),
        _ => bid.to_string(),
    }
}

impl Suit {
    fn symbol(&self) -> &'static str {
        match self {
            Suit::Hearts => "♥",
            Suit::Diamonds => "♦",
            Suit::Clubs => "♣",
            Suit::Spades => "♠",
        }
    }
}

impl Card {
    fn table_card(&self) -> TableCard {
        let value = match self.value {
            JACK => "J".to_string(),
            12 => "Q".to_string(),
            13 => "K".to_string(),
            14 => "A".to_string(),
            v => v.to_string(),
        };
        TableCard {
            id: self.id,
            label: format!("{}{}", value, self.suit.symbol()),
            suit: format!("{:?}", self.suit).to_lowercase(),
        }
    }
}

// Rooms end after this many hands if no team reached the threshold first
const ROOM_MAX_HANDS: usize = 12;

// The suits trump can be named, in the order of the NameTrump moves
const TRUMP_CHOICES: [Suit; 4] = [Suit::Clubs, Suit::Diamonds, Suit::Hearts, Suit::Spades];

impl RoomGame for KaiboshGame {
    const ID: &'static str = "kaibosh";
    const NAME: &'static str = "Kaibosh";
    const PLAYER_COUNTS: &'static [usize] = &[4];

    type View = PlayerView;

    fn new_room(_num_players: usize, human_players: Vec<usize>) -> Self {
        let mut game = Self::new();
        // Start with a random deal instead of always letting seat 0 bid first
        game.dealer = rand::Rng::gen_range(&mut thread_rng(), 0..4);
        game.new_hand();
        game.human_players = human_players;
        game.max_hands = Some(ROOM_MAX_HANDS);
        game
    }

    fn num_players(&self) -> usize {
        4
    }

    fn room_status(&self) -> RoomStatus {
        RoomStatus {
            current_player: self.current_player,
            game_over: self.winner.is_some(),
            current_is_human: self.human_players.contains(&self.current_player),
            trick_count: self.trick_count,
        }
    }

    fn player_view(&self, player: usize) -> PlayerView {
        self.view_for(player)
    }

    fn table(&self, player: usize) -> Table {
        let view = self.view_for(player);
        let hand: Vec<TableCard> = view.hand.iter().map(|c| c.table_card()).collect();
        let legal_moves = view
            .legal_moves
            .iter()
            .map(|&action| match self.state {
                GameState::Bidding => TableMove::new(
                    action,
                    match action {
                        PASS => "Pass".to_string(),
                        KAIBOSH => "Kaibosh (take all 6 tricks alone)".to_string(),
                        MISDEAL => "Call a misdeal".to_string(),
                        n => format!("Bid {}", n),
                    },
                ),
                GameState::NameTrump => {
                    let suit = TRUMP_CHOICES[action as usize];
                    TableMove::new(action, format!("Name {} {:?} trump", suit.symbol(), suit))
                }
                GameState::Play => TableMove::card(action, &hand),
            })
            .collect();
        let team = player % 2;
        let action = match self.state {
            GameState::Bidding => "Bid how many tricks your team will take, or pass".to_string(),
            GameState::NameTrump => format!("Player {} names trump", self.current_player + 1),
            GameState::Play => "Play a card".to_string(),
        };
        let bids: Vec<String> = (0..4)
            .filter_map(|p| self.bids[p].map(|b| format!("player {} {}", p + 1, bid_label(b))))
            .collect();
        let mut details = vec![action];
        if !bids.is_empty() {
            details.push(format!("Bids: {}", bids.join(", ")));
        }
        if let (Some(bidder), Some(bid)) = (self.bidder, self.high_bid) {
            details.push(format!(
                "Player {} won the bid with {}",
                bidder + 1,
                bid_label(bid)
            ));
        }
        if let Some(trump) = self.trump {
            details.push(format!(
                "Trump: {} {:?} (the other jack of its colour counts as trump)",
                trump.symbol(),
                trump
            ));
        }
        if let Some(out) = view.sitting_out {
            details.push(format!("Player {} sits out this hand", out + 1));
        }
        details.push(format!(
            "Tricks: your team {}, opponents {}",
            self.tricks_taken[team],
            self.tricks_taken[1 - team]
        ));
        let end = match self.max_hands {
            Some(max) => format!(
                "Hand {} of {}: the first team to {} wins, or the team ahead after the last hand",
                (self.hands_played + 1).min(max),
                max,
                self.score_threshold
            ),
            None => format!("First team to {} wins", self.score_threshold),
        };
        details.push(format!(
            "Your partner is player {}. {}",
            (player + 2) % 4 + 1,
            end
        ));
        Table {
            current_player: self.current_player,
            game_over: self.winner.is_some(),
            winners: match self.winner {
                Some(t) => vec![t, t + 2],
                None => vec![],
            },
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
            scores: (0..4).map(|p| self.scores[p % 2]).collect(),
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
        self.apply_move(Some(action));
        Ok(())
    }

    fn ai_move(&self, iterations: usize, threads: usize) -> i32 {
        let mut game = self.clone();
        // Evaluate a single hand, as get_mcts_move does
        game.score_threshold = -10000;
        let mut ismcts = IsmctsHandler::new(game);
        ismcts.run_iterations(threads, (iterations / threads).max(1));
        ismcts.best_move().expect("should have a move to make")
    }
}

pub fn get_mcts_move(game: &KaiboshGame, iterations: i32) -> i32 {
    let mut new_game = game.clone();
    new_game.score_threshold = -10000;
    let mut ismcts = IsmctsHandler::new(new_game);
    let parallel_threads: usize = 1;
    ismcts.run_iterations(
        parallel_threads,
        (iterations as f64 / parallel_threads as f64) as usize,
    );
    ismcts.best_move().expect("should have a move to make")
}

// Tests for game logic
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_bid_to_string_kaibosh() {
        assert_eq!(bid_to_string(KAIBOSH), "kaibosh");
    }

    #[test]
    fn test_bid_to_string_numeric() {
        assert_eq!(bid_to_string(10), "10");
    }

    #[test]
    fn test_new_game() {
        let game = KaiboshGame::new();
        // Each player should have 6 cards
        assert!(game.hands.iter().all(|hand| hand.len() == 6));
        // The game should start with the first player
        assert_eq!(game.current_player, 0);
        // The initial game state should be bidding
        assert_eq!(game.state, GameState::Bidding);
        // No bids should be placed yet
        assert!(game.bids.iter().all(|&bid| bid.is_none()));
        // No voids should be known at the start
        assert!(game.voids.iter().all(|void| void.is_empty()));
    }

    // Additional tests
    #[test]
    fn test_bid_function_increases_bid() {
        let mut game = KaiboshGame::new();
        game.bid(Some(5));
        assert_eq!(game.bids[0], Some(5));
    }

    #[test]
    #[should_panic(expected = "bid must increase")]
    fn test_bid_function_panics_on_lower_bid() {
        let mut game = KaiboshGame::new();
        game.bid(Some(5));
        game.current_player = 1; // Move to next player
        game.bid(Some(4)); // This should panic
    }

    #[test]
    fn test_bid_function_kaibosh_ends_bidding() {
        let mut game = KaiboshGame::new();
        game.bid(Some(KAIBOSH));
        assert_eq!(game.state, GameState::NameTrump);
    }

    #[test]
    fn test_play_card_moves_card_from_hand_to_trick() {
        let mut game = KaiboshGame::new();
        let test_card = Card {
            id: 0,
            value: 9,
            suit: Suit::Hearts,
        };
        game.hands[0] = vec![test_card]; // Simplify the hand for the test
        game.play_card(0);
        assert!(game.hands[0].is_empty());
        assert_eq!(game.current_trick[0], Some(test_card));
    }

    #[test]
    fn test_game_over_returns_true_when_score_exceeds_threshold() {
        let mut game = KaiboshGame::new();
        game.scores[0] = 26; // Set score above threshold
        assert!(game.game_over());
    }

    #[test]
    fn test_new_hand_resets_game_state() {
        let mut game = KaiboshGame::new();
        game.new_hand();
        assert_eq!(game.state, GameState::Bidding);
        // No bids should be placed yet
        assert!(game.bids.iter().all(|&bid| bid.is_none()));
        // Trick should be empty
        assert!(game.current_trick.iter().all(|&card| card.is_none()));
        // Each player should have 6 cards
        assert!(game.hands.iter().all(|hand| hand.len() == 6));
        // No voids should be known at the start of a new hand
        assert!(game.voids.iter().all(|void| void.is_empty()));
    }

    #[test]
    fn test_bid_function_allows_higher_bid() {
        let mut game = KaiboshGame::new();
        game.bid(Some(5));
        game.current_player = 1; // Move to next player
        game.bid(Some(6)); // This should succeed
        assert_eq!(game.bids[1], Some(6));
    }

    #[test]
    fn test_bid_function_progresses_player() {
        let mut game = KaiboshGame::new();
        game.bid(Some(5));
        assert_eq!(game.current_player, 1); // Should move to the next player
    }

    #[test]
    fn test_bid_function_handles_pass() {
        let mut game = KaiboshGame::new();
        game.bid(None); // Player 0 passes
        assert_eq!(game.bids[0], Some(PASS));
        assert_eq!(game.current_player, 1); // Should move to the next player
    }

    #[test]
    fn test_bid_function_ends_with_kaibosh_bid() {
        let mut game = KaiboshGame::new();
        game.bid(Some(KAIBOSH)); // Player 0 bids Kaibosh
        assert_eq!(game.bids[0], Some(KAIBOSH));
        assert_eq!(game.state, GameState::NameTrump); // State should change to Play
    }

    #[test]
    fn test_check_trick_and_hand_end_ends_hand() {
        let mut game = KaiboshGame::new();
        for i in 0..4 {
            game.hands[i].clear(); // Simulate that all hands are played
        }
        game.check_trick_and_hand_end();
        assert!(game.hands.iter().all(|hand| hand.is_empty())); // All hands should be empty
        assert_eq!(game.state, GameState::Bidding); // New hand should start, state should reset to Bidding
    }

    #[test]
    fn test_game_over_false_when_under_threshold() {
        let mut game = KaiboshGame::new();
        game.scores[0] = 10; // Set score below threshold
        assert!(!game.game_over());
    }

    #[test]
    fn test_bidding_options_includes_kaibosh() {
        let game = KaiboshGame::new();
        assert!(game.bidding_options().contains(&KAIBOSH));
    }

    #[test]
    fn test_bidding_options_excludes_lower_bids() {
        let mut game = KaiboshGame::new();
        game.bid(Some(5));
        game.current_player = 1; // Move to next player to test options
        let options = game.bidding_options();
        for i in 0..=5 {
            assert!(
                !options.contains(&i),
                "Options should not include bid lower than 5, found {}",
                i
            );
        }
    }

    #[test]
    fn test_bidding_options_includes_higher_bids_after_bid() {
        let mut game = KaiboshGame::new();
        game.bid(Some(5));
        game.current_player = 1; // Move to next player to test options
        let options = game.bidding_options();
        assert!(options.contains(&6), "Options should include 6");
        assert!(options.contains(&KAIBOSH), "Options should include kaibosh");
    }

    #[test]
    fn test_play_options_follow_suit() {
        let mut game = KaiboshGame::new();
        game.lead_card = Some(Card {
            id: 0,
            value: 9,
            suit: Suit::Hearts,
        });
        game.hands[0] = vec![
            Card {
                id: 1,
                value: 10,
                suit: Suit::Hearts,
            }, // should be included
            Card {
                id: 2,
                value: 11,
                suit: Suit::Diamonds,
            }, // should not be included
        ];
        game.current_player = 0;
        let options = game.play_options();
        assert_eq!(options.len(), 1);
        assert!(options.contains(&1));
    }

    #[test]
    fn test_play_options_no_lead_suit() {
        let mut game = KaiboshGame::new();
        game.lead_card = Some(Card {
            id: 0,
            value: 9,
            suit: Suit::Hearts,
        });
        game.hands[0] = vec![
            Card {
                id: 1,
                value: 10,
                suit: Suit::Diamonds,
            }, // should be included
            Card {
                id: 2,
                value: 11,
                suit: Suit::Clubs,
            }, // should be included
        ];
        game.current_player = 0;
        let options = game.play_options();
        assert_eq!(options.len(), 2);
        assert!(options.contains(&1) && options.contains(&2));
    }

    #[test]
    fn test_play_options_all_cards() {
        let mut game = KaiboshGame::new();
        game.lead_card = None; // No lead card yet
        game.hands[0] = vec![
            Card {
                id: 1,
                value: 10,
                suit: Suit::Diamonds,
            },
            Card {
                id: 2,
                value: 11,
                suit: Suit::Clubs,
            },
        ];
        game.current_player = 0;
        let options = game.play_options();
        assert_eq!(options.len(), 2);
        assert!(options.contains(&1) && options.contains(&2));
    }

    #[test]
    fn test_calculate_scores_bidder_wins() {
        let mut game = KaiboshGame::new();
        game.bids[0] = Some(2); // Player 0 bids 2
        game.tricks_taken[0] = 2; // Player 0's team wins 2 tricks
        game.calculate_scores();
        assert_eq!(game.scores[0], 2); // Player 0's team should score 2 points
    }

    #[test]
    fn test_calculate_scores_bidder_loses() {
        let mut game = KaiboshGame::new();
        game.bids[0] = Some(3); // Player 0 bids 3
        game.tricks_taken[0] = 2; // Player 0's team wins 2 tricks, less than the bid
        game.calculate_scores();
        assert_eq!(game.scores[0], -3); // Player 0's team should lose 3 points
    }

    #[test]
    fn test_calculate_scores_kaibosh_win() {
        let mut game = KaiboshGame::new();
        game.bids[0] = Some(KAIBOSH); // Player 0 bids KAIBOSH
        game.tricks_taken[0] = 6; // Player 0's team wins all 6 tricks
        game.calculate_scores();
        assert_eq!(game.scores[0], 12); // Player 0's team should score 12 points
    }

    #[test]
    fn test_calculate_scores_kaibosh_lose() {
        let mut game = KaiboshGame::new();
        game.bids[0] = Some(KAIBOSH); // Player 0 bids KAIBOSH
        game.tricks_taken[0] = 5; // Player 0's team wins 5 tricks, not all
        game.tricks_taken[1] = 1; // Player 1's team wins 1 trick
        game.calculate_scores();
        assert_eq!(game.scores[0], -12); // Player 0's team should lose 12 points
        assert_eq!(game.scores[1], 1); // Player 1's team should score 1 point
    }

    #[test]
    fn test_calculate_scores_defender_scores() {
        let mut game = KaiboshGame::new();
        game.bids[2] = Some(3); // Player 2 bids 3
        game.tricks_taken[1] = 4; // Player 2's team (defenders) wins 4 tricks
        game.calculate_scores();
        assert_eq!(game.scores[1], 4); // Player 2's team should score 4 points
    }
}
#[test]
fn test_misdeal_with_four_nines() {
    let mut game = KaiboshGame::new();
    // Set up a hand with four nines for the current player
    game.hands[game.current_player] = vec![
        Card {
            value: 9,
            suit: Suit::Hearts,
            id: 0,
        },
        Card {
            value: 9,
            suit: Suit::Diamonds,
            id: 1,
        },
        Card {
            value: 9,
            suit: Suit::Clubs,
            id: 2,
        },
        Card {
            value: 9,
            suit: Suit::Spades,
            id: 3,
        },
        Card {
            value: 10,
            suit: Suit::Hearts,
            id: 4,
        },
        Card {
            value: 10,
            suit: Suit::Diamonds,
            id: 5,
        },
    ];
    assert!(game.check_for_misdeal(game.current_player));
}

#[test]
fn test_misdeal_with_three_nines_two_tens() {
    let mut game = KaiboshGame::new();
    // Set up a hand with three nines and two tens for the current player
    game.hands[game.current_player] = vec![
        Card {
            value: 9,
            suit: Suit::Hearts,
            id: 0,
        },
        Card {
            value: 9,
            suit: Suit::Diamonds,
            id: 1,
        },
        Card {
            value: 9,
            suit: Suit::Clubs,
            id: 2,
        },
        Card {
            value: 10,
            suit: Suit::Spades,
            id: 3,
        },
        Card {
            value: 10,
            suit: Suit::Hearts,
            id: 4,
        },
        Card {
            value: 11,
            suit: Suit::Diamonds,
            id: 5,
        },
    ];
    assert!(game.check_for_misdeal(game.current_player));
}

#[test]
fn test_get_moves_includes_misdeal() {
    let mut game = KaiboshGame::new();
    // Set up a hand with four nines for the current player
    game.hands[game.current_player] = vec![
        Card {
            value: 9,
            suit: Suit::Hearts,
            id: 0,
        },
        Card {
            value: 9,
            suit: Suit::Diamonds,
            id: 1,
        },
        Card {
            value: 9,
            suit: Suit::Clubs,
            id: 2,
        },
        Card {
            value: 9,
            suit: Suit::Spades,
            id: 3,
        },
        Card {
            value: 10,
            suit: Suit::Hearts,
            id: 4,
        },
        Card {
            value: 10,
            suit: Suit::Diamonds,
            id: 5,
        },
    ];
    let moves = game.get_moves();
    assert!(
        moves.contains(&MISDEAL),
        "get_moves should include MISDEAL for a misdeal-eligible hand"
    );
}

#[test]
fn test_bid_with_misdeal_advances_game_state() {
    let mut game = KaiboshGame::new();
    // Set up a hand with four nines for the current player
    game.hands[game.current_player] = vec![
        Card {
            value: 9,
            suit: Suit::Hearts,
            id: 0,
        },
        Card {
            value: 9,
            suit: Suit::Diamonds,
            id: 1,
        },
        Card {
            value: 9,
            suit: Suit::Clubs,
            id: 2,
        },
        Card {
            value: 9,
            suit: Suit::Spades,
            id: 3,
        },
        Card {
            value: 10,
            suit: Suit::Hearts,
            id: 4,
        },
        Card {
            value: 10,
            suit: Suit::Diamonds,
            id: 5,
        },
    ];
    game.bid(Some(MISDEAL));
    assert_eq!(
        game.state,
        GameState::Bidding,
        "Game state should be reset to Bidding after a misdeal"
    );
    // The dealer starts as player 3, so the next one is player 0
    assert_eq!(
        game.dealer, 0,
        "Dealer should advance to the next player after a misdeal"
    );
}

#[test]
fn test_no_misdeal_with_insufficient_nines_or_tens() {
    let mut game = KaiboshGame::new();
    // Set up a hand without the necessary nines or tens for misdeal
    game.hands[game.current_player] = vec![
        Card {
            value: 9,
            suit: Suit::Hearts,
            id: 0,
        },
        Card {
            value: 9,
            suit: Suit::Diamonds,
            id: 1,
        },
        Card {
            value: 10,
            suit: Suit::Hearts,
            id: 2,
        },
        Card {
            value: 11,
            suit: Suit::Hearts,
            id: 3,
        },
        Card {
            value: 12,
            suit: Suit::Hearts,
            id: 4,
        },
        Card {
            value: 13,
            suit: Suit::Hearts,
            id: 5,
        },
    ];
    assert!(!game.check_for_misdeal(game.current_player));
}

#[cfg(test)]
mod rule_tests {
    use super::*;

    fn card(value: i32, suit: Suit, id: i32) -> Card {
        Card { value, suit, id }
    }

    #[test]
    fn scores_carry_over_and_tricks_reset_between_hands() {
        let mut game = KaiboshGame::new();
        game.scores = [10, 4];
        game.tricks_taken = [3, 3];
        game.new_hand();
        assert_eq!(game.scores, [10, 4]);
        assert_eq!(game.tricks_taken, [0, 0]);
    }

    #[test]
    fn every_player_may_pass_and_all_passing_redeals() {
        let mut game = KaiboshGame::new();
        let dealer = game.dealer;
        game.apply_move(Some(2));
        for _ in 0..3 {
            assert!(game.get_moves().contains(&PASS));
            game.apply_move(Some(PASS));
        }
        assert_eq!(game.state, GameState::NameTrump);
        assert_eq!(game.high_bid, Some(2));

        let mut game = KaiboshGame::new();
        for _ in 0..4 {
            game.apply_move(Some(PASS));
        }
        assert_eq!(game.state, GameState::Bidding);
        assert!(game.bids.iter().all(|b| b.is_none()));
        assert_eq!(game.dealer, (dealer + 1) % 4);
    }

    #[test]
    fn the_left_bower_follows_trump() {
        let mut game = KaiboshGame::new();
        game.state = GameState::Play;
        game.trump = Some(Suit::Clubs);
        game.lead_card = Some(card(14, Suit::Clubs, 100));
        game.current_trick[3] = game.lead_card;
        game.current_player = 0;
        // The jack of spades is a club when clubs are trump
        game.hands[0] = vec![card(JACK, Suit::Spades, 0), card(10, Suit::Spades, 1)];
        assert_eq!(game.get_moves(), vec![0]);
        // A spade lead can't be followed with it
        game.lead_card = Some(card(14, Suit::Spades, 100));
        assert_eq!(game.get_moves(), vec![1]);
    }

    #[test]
    fn the_game_ends_when_a_team_reaches_the_threshold_ahead() {
        let mut game = KaiboshGame::new();
        game.scores = [25, 25];
        assert!(!game.game_over());
        game.scores = [27, 25];
        assert!(game.game_over());
    }

    #[test]
    fn rooms_end_after_the_last_hand_when_a_team_is_ahead() {
        let mut game = <KaiboshGame as RoomGame>::new_room(4, vec![]);
        game.hands_played = ROOM_MAX_HANDS;
        game.scores = [3, 3];
        assert!(!game.game_over());
        game.scores = [3, -2];
        assert!(game.game_over());
    }
}
