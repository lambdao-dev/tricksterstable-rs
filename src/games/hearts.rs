/*
Game: Hearts
Traditional trick-taking game for 3 or 4 players.

- 4 players use the full deck (13 cards each) and pass left, right, across, then hold.
- 3 players remove the 2 of diamonds (17 cards each) and pass left, right, then hold.
- The 2 of clubs leads the first trick, and no points can be played on it unless a
  player has nothing else.
- Hearts can't be led until a heart has been played, unless the leader has only hearts.
- Each heart is worth 1 point and the queen of spades 13. Taking all 26 points
  ("shooting the moon") scores 0 and gives every other player 26 instead.
- The game ends when a player reaches 100 points at the end of a hand. The lowest
  score wins; if the lowest score is tied another hand is played.
*/

use std::cmp::Ordering;

use enum_iterator::{all, Sequence};
use ismcts::IsmctsHandler;
use rand::{seq::SliceRandom, thread_rng, Rng};
use serde::{Deserialize, Serialize};

use crate::room::{LastTrick, RoomGame, RoomStatus, Table, TableCard, TableMove};
use crate::utils::shuffle_and_divide_matching_cards;

// Used by human players to confirm or undo the cards they selected to pass
pub const CONFIRM_PASS: i32 = -2;
pub const UNDO_PASS: i32 = -3;

const PASS_COUNT: usize = 3;
const POINTS_PER_HAND: i32 = 26;
const GAME_OVER_SCORE: i32 = 100;
const QUEEN: i32 = 12;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum State {
    #[default]
    // Each player selects cards to pass
    Pass,
    // Trick play
    Play,
}

#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    Serialize,
    Deserialize,
    Sequence,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
)]
#[serde(rename_all = "camelCase")]
pub enum Suit {
    #[default]
    Clubs = 0,
    Diamonds = 1,
    Spades = 2,
    Hearts = 3,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum PassDirection {
    #[default]
    Left,
    Right,
    Across,
    Hold,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct Card {
    pub id: i32,
    pub suit: Suit,
    // 2-10, jack 11, queen 12, king 13, ace 14
    pub value: i32,
}

impl Card {
    pub fn points(&self) -> i32 {
        match (self.suit, self.value) {
            (Suit::Hearts, _) => 1,
            (Suit::Spades, QUEEN) => 13,
            _ => 0,
        }
    }

    fn is_two_of_clubs(&self) -> bool {
        self.suit == Suit::Clubs && self.value == 2
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeartsGame {
    // 3 or 4
    pub num_players: usize,
    pub state: State,
    // Which player is making a move now. While passing, humans may pass in any order.
    pub current_player: usize,
    // Player who led the current trick
    pub lead_player: usize,
    pub dealer: usize,
    pub hands: Vec<Vec<Card>>,
    // Cards each player has played in the current trick
    pub current_trick: Vec<Option<Card>>,
    // The previous trick and who won it, so players can see what happened
    pub last_trick: Vec<Option<Card>>,
    pub last_trick_winner: Option<usize>,
    // Points the winner of the last trick took with it
    #[serde(default)]
    pub last_trick_points: i32,
    pub tricks_played: usize,
    // Tricks completed this game (tricks_played resets every hand)
    #[serde(default)]
    pub trick_count: usize,
    pub pass_direction: PassDirection,
    // Cards each player chose to pass this hand (kept after passing so the passer knows where they are)
    pub passed_cards: Vec<Vec<Card>>,
    pub pass_confirmed: Vec<bool>,
    // Voids revealed when a player couldn't follow the lead suit (used during determination)
    pub voids: Vec<Vec<Suit>>,
    pub hearts_broken: bool,
    // Points taken in the current hand
    pub hand_points: Vec<i32>,
    // Points scored in the previous hand (after shooting the moon is applied)
    pub last_hand_points: Option<Vec<i32>>,
    pub scores: Vec<i32>,
    // Current hand, starting at 1
    pub round: usize,
    pub winner: Option<usize>,
    // Which players are human (they get confirm/undo steps when passing)
    pub human_players: Vec<usize>,
    // Stop after the current hand (used for AI simulations)
    #[serde(default)]
    pub single_hand: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerView {
    pub player: usize,
    pub num_players: usize,
    pub state: State,
    pub current_player: usize,
    pub lead_player: usize,
    pub dealer: usize,
    pub round: usize,
    pub scores: Vec<i32>,
    pub hand_points: Vec<i32>,
    pub last_hand_points: Option<Vec<i32>>,
    pub winner: Option<usize>,
    // Only this player's hand is visible
    pub hand: Vec<Card>,
    pub hand_sizes: Vec<usize>,
    pub current_trick: Vec<Option<Card>>,
    pub last_trick: Vec<Option<Card>>,
    pub last_trick_winner: Option<usize>,
    pub last_trick_points: i32,
    // Who is winning the trick on the table so far (None before the lead)
    pub trick_leader: Option<usize>,
    // Points in the cards on the table so far
    pub trick_points: i32,
    pub tricks_played: usize,
    pub trick_count: usize,
    pub pass_direction: PassDirection,
    // Player this player passes to (None when holding)
    pub pass_target: Option<usize>,
    // Cards this player selected to pass
    pub passed_cards: Vec<Card>,
    // Cards this player received (empty until everyone has passed)
    pub received_cards: Vec<Card>,
    pub pass_confirmed: Vec<bool>,
    pub hearts_broken: bool,
    pub voids: Vec<Vec<Suit>>,
    // Empty unless this player can move now
    pub legal_moves: Vec<i32>,
}

impl HeartsGame {
    pub fn new(num_players: usize) -> Self {
        Self::new_with_human_players(num_players, vec![])
    }

    pub fn new_with_human_players(num_players: usize, human_players: Vec<usize>) -> Self {
        assert!(
            (3..=4).contains(&num_players),
            "Hearts is for 3 or 4 players"
        );
        let mut game = Self {
            num_players,
            human_players,
            scores: vec![0; num_players],
            ..Default::default()
        };
        game.dealer = thread_rng().gen_range(0..num_players);
        game.deal();
        game
    }

    pub fn is_human(&self, player: usize) -> bool {
        self.human_players.contains(&player)
    }

    pub fn deck(num_players: usize) -> Vec<Card> {
        let mut deck = Vec::new();
        for suit in all::<Suit>() {
            for value in 2..=14 {
                // 3 players remove the 2 of diamonds so the deck divides evenly
                if num_players == 3 && suit == Suit::Diamonds && value == 2 {
                    continue;
                }
                deck.push(Card {
                    id: suit as i32 * 13 + (value - 2),
                    suit,
                    value,
                });
            }
        }
        deck.shuffle(&mut thread_rng());
        deck
    }

    fn pass_cycle(&self) -> &'static [PassDirection] {
        if self.num_players == 3 {
            &[
                PassDirection::Left,
                PassDirection::Right,
                PassDirection::Hold,
            ]
        } else {
            &[
                PassDirection::Left,
                PassDirection::Right,
                PassDirection::Across,
                PassDirection::Hold,
            ]
        }
    }

    // Called at the start of a game and when a new hand is dealt
    pub fn deal(&mut self) {
        let n = self.num_players;
        self.round += 1;
        self.dealer = (self.dealer + 1) % n;
        let cycle = self.pass_cycle();
        self.pass_direction = cycle[(self.round - 1) % cycle.len()];
        self.hands = vec![vec![]; n];
        self.current_trick = vec![None; n];
        self.last_trick = vec![None; n];
        self.last_trick_winner = None;
        self.tricks_played = 0;
        self.passed_cards = vec![vec![]; n];
        self.pass_confirmed = vec![false; n];
        self.voids = vec![vec![]; n];
        self.hearts_broken = false;
        self.hand_points = vec![0; n];

        let deck = HeartsGame::deck(n);
        let hand_size = deck.len() / n;
        for (i, chunk) in deck.chunks(hand_size).enumerate() {
            self.hands[i] = chunk.to_vec();
            self.hands[i].sort_by(card_sorter);
        }

        if self.pass_direction == PassDirection::Hold {
            self.start_play();
        } else {
            self.state = State::Pass;
            self.current_player = self.next_passer().unwrap();
        }
    }

    pub fn pass_target(&self, player: usize) -> Option<usize> {
        let n = self.num_players;
        match self.pass_direction {
            PassDirection::Left => Some((player + 1) % n),
            PassDirection::Right => Some((player + n - 1) % n),
            PassDirection::Across => Some((player + 2) % n),
            PassDirection::Hold => None,
        }
    }

    // CPU players pass first so they never hold up humans, who can pass in any order
    fn next_passer(&self) -> Option<usize> {
        let order: Vec<usize> = (1..=self.num_players)
            .map(|offset| (self.dealer + offset) % self.num_players)
            .filter(|p| !self.pass_confirmed[*p])
            .collect();
        order
            .iter()
            .find(|p| !self.is_human(**p))
            .or(order.first())
            .copied()
    }

    fn start_play(&mut self) {
        self.state = State::Play;
        self.current_player = self
            .hands
            .iter()
            .position(|h| h.iter().any(|c| c.is_two_of_clubs()))
            .expect("someone should have the 2 of clubs");
        self.lead_player = self.current_player;
    }

    pub fn get_moves(&self) -> Vec<i32> {
        match self.state {
            State::Pass => self.pass_moves(self.current_player),
            State::Play => self.playable_card_ids(),
        }
    }

    // Moves a given player can make right now (several players can act while passing)
    pub fn moves_for(&self, player: usize) -> Vec<i32> {
        if self.winner.is_some() {
            return vec![];
        }
        match self.state {
            State::Pass => self.pass_moves(player),
            State::Play if player == self.current_player => self.playable_card_ids(),
            State::Play => vec![],
        }
    }

    fn pass_moves(&self, player: usize) -> Vec<i32> {
        if self.pass_confirmed[player] {
            return vec![];
        }
        let selected = &self.passed_cards[player];
        let mut moves = if selected.len() < PASS_COUNT {
            self.hands[player].iter().map(|c| c.id).collect()
        } else {
            vec![CONFIRM_PASS]
        };
        if self.is_human(player) && !selected.is_empty() {
            moves.push(UNDO_PASS);
        }
        moves
    }

    pub fn playable_card_ids(&self) -> Vec<i32> {
        let hand = &self.hands[self.current_player];
        let ids = |cards: Vec<&Card>| -> Vec<i32> { cards.iter().map(|c| c.id).collect() };

        let lead_suit = self.current_trick[self.lead_player].map(|c| c.suit);
        let first_trick = self.tricks_played == 0;

        match lead_suit {
            None => {
                if first_trick {
                    return ids(hand.iter().filter(|c| c.is_two_of_clubs()).collect());
                }
                let non_hearts: Vec<&Card> =
                    hand.iter().filter(|c| c.suit != Suit::Hearts).collect();
                if !self.hearts_broken && !non_hearts.is_empty() {
                    ids(non_hearts)
                } else {
                    ids(hand.iter().collect())
                }
            }
            Some(lead_suit) => {
                let following: Vec<&Card> = hand.iter().filter(|c| c.suit == lead_suit).collect();
                if !following.is_empty() {
                    return ids(following);
                }
                if first_trick {
                    // No points on the first trick unless there is no other choice
                    let no_points: Vec<&Card> = hand.iter().filter(|c| c.points() == 0).collect();
                    if !no_points.is_empty() {
                        return ids(no_points);
                    }
                }
                ids(hand.iter().collect())
            }
        }
    }

    // Validated move for untrusted input (e.g. from a network client)
    pub fn try_apply_move(&mut self, player: usize, action: i32) -> Result<(), String> {
        if self.winner.is_some() {
            return Err("game is over".to_string());
        }
        if self.state == State::Play && player != self.current_player {
            return Err(format!("it is not player {}'s turn", player));
        }
        if !self.moves_for(player).contains(&action) {
            return Err(format!("invalid move: {}", action));
        }
        match self.state {
            State::Pass => self.apply_pass(player, action),
            State::Play => self.apply_play(action),
        }
        Ok(())
    }

    pub fn apply_move(&mut self, action: i32) {
        if !self.get_moves().contains(&action) {
            println!("Invalid move: {}", action);
            println!("Moves: {:?}", self.get_moves());
            panic!("Invalid move");
        }
        match self.state {
            State::Pass => self.apply_pass(self.current_player, action),
            State::Play => self.apply_play(action),
        }
    }

    fn apply_pass(&mut self, player: usize, action: i32) {
        match action {
            CONFIRM_PASS => {
                self.pass_confirmed[player] = true;
                self.advance_pass();
            }
            UNDO_PASS => {
                let cards = std::mem::take(&mut self.passed_cards[player]);
                self.hands[player].extend(cards);
                self.hands[player].sort_by(card_sorter);
            }
            id => {
                let pos = self.hands[player].iter().position(|c| c.id == id).unwrap();
                let card = self.hands[player].remove(pos);
                self.passed_cards[player].push(card);
                // CPU players don't need a confirmation step
                if self.passed_cards[player].len() == PASS_COUNT && !self.is_human(player) {
                    self.pass_confirmed[player] = true;
                    self.advance_pass();
                }
            }
        }
    }

    fn advance_pass(&mut self) {
        match self.next_passer() {
            Some(player) => self.current_player = player,
            None => {
                // Everyone has passed: hand over the cards and start trick play
                for player in 0..self.num_players {
                    let target = self.pass_target(player).unwrap();
                    let cards = self.passed_cards[player].clone();
                    self.hands[target].extend(cards);
                }
                for hand in self.hands.iter_mut() {
                    hand.sort_by(card_sorter);
                }
                self.start_play();
            }
        }
    }

    fn apply_play(&mut self, action: i32) {
        let player = self.current_player;
        let pos = self.hands[player]
            .iter()
            .position(|c| c.id == action)
            .unwrap();
        let card = self.hands[player].remove(pos);

        if let Some(lead) = self.current_trick[self.lead_player] {
            if card.suit != lead.suit && !self.voids[player].contains(&lead.suit) {
                // Player has revealed a void
                self.voids[player].push(lead.suit);
            }
        }
        if card.suit == Suit::Hearts {
            self.hearts_broken = true;
        }
        self.current_trick[player] = Some(card);
        self.current_player = (player + 1) % self.num_players;

        if self.current_trick.iter().all(|c| c.is_some()) {
            self.end_trick();
        }
    }

    pub fn trick_winner(&self) -> usize {
        self.trick_leader().unwrap()
    }

    // Who holds the highest card of the led suit among the cards played so far
    // (None before the lead)
    pub fn trick_leader(&self) -> Option<usize> {
        let lead_suit = self.current_trick[self.lead_player]?.suit;
        (0..self.num_players)
            .filter(|p| self.current_trick[*p].is_some_and(|c| c.suit == lead_suit))
            .max_by_key(|p| self.current_trick[*p].unwrap().value)
    }

    // Points in the cards played to the current trick so far
    pub fn trick_points(&self) -> i32 {
        self.current_trick
            .iter()
            .flatten()
            .map(|c| c.points())
            .sum()
    }

    fn end_trick(&mut self) {
        let winner = self.trick_winner();
        let points = self.trick_points();
        self.hand_points[winner] += points;
        self.last_trick = std::mem::replace(&mut self.current_trick, vec![None; self.num_players]);
        self.last_trick_winner = Some(winner);
        self.last_trick_points = points;
        self.tricks_played += 1;
        self.trick_count += 1;
        self.lead_player = winner;
        self.current_player = winner;

        if self.hands.iter().all(|h| h.is_empty()) {
            self.end_hand();
        }
    }

    fn end_hand(&mut self) {
        let mut points = self.hand_points.clone();
        if let Some(shooter) = points.iter().position(|p| *p == POINTS_PER_HAND) {
            // Shot the moon
            points = (0..self.num_players)
                .map(|p| if p == shooter { 0 } else { POINTS_PER_HAND })
                .collect();
        }
        for (score, p) in self.scores.iter_mut().zip(points.iter()) {
            *score += p;
        }
        self.last_hand_points = Some(points.clone());

        if self.single_hand {
            // Only the outcome of this hand matters for simulations
            self.winner = (0..self.num_players).min_by_key(|p| points[*p]);
            return;
        }

        if *self.scores.iter().max().unwrap() >= GAME_OVER_SCORE {
            let lowest = *self.scores.iter().min().unwrap();
            let leaders: Vec<usize> = (0..self.num_players)
                .filter(|p| self.scores[*p] == lowest)
                .collect();
            if leaders.len() == 1 {
                self.winner = Some(leaders[0]);
                return;
            }
            // Tied for the lowest score: keep playing
        }
        self.deal();
    }

    // State as seen by a single player, with other players' hands hidden
    pub fn view_for(&self, player: usize) -> PlayerView {
        let received_cards = if self.state == State::Play {
            (0..self.num_players)
                .filter(|p| self.pass_target(*p) == Some(player))
                .flat_map(|p| self.passed_cards[p].clone())
                .collect()
        } else {
            vec![]
        };
        PlayerView {
            player,
            num_players: self.num_players,
            state: self.state.clone(),
            current_player: self.current_player,
            lead_player: self.lead_player,
            dealer: self.dealer,
            round: self.round,
            scores: self.scores.clone(),
            hand_points: self.hand_points.clone(),
            last_hand_points: self.last_hand_points.clone(),
            winner: self.winner,
            hand: self.hands[player].clone(),
            hand_sizes: self.hands.iter().map(|h| h.len()).collect(),
            current_trick: self.current_trick.clone(),
            last_trick: self.last_trick.clone(),
            last_trick_winner: self.last_trick_winner,
            last_trick_points: self.last_trick_points,
            trick_leader: self.trick_leader(),
            trick_points: self.trick_points(),
            tricks_played: self.tricks_played,
            trick_count: self.trick_count,
            pass_direction: self.pass_direction,
            pass_target: self.pass_target(player),
            passed_cards: self.passed_cards[player].clone(),
            received_cards,
            pass_confirmed: self.pass_confirmed.clone(),
            hearts_broken: self.hearts_broken,
            voids: self.voids.clone(),
            legal_moves: self.moves_for(player),
        }
    }
}

impl Card {
    fn table_card(&self) -> TableCard {
        let (symbol, suit) = match self.suit {
            Suit::Clubs => ("♣", "clubs"),
            Suit::Diamonds => ("♦", "diamonds"),
            Suit::Spades => ("♠", "spades"),
            Suit::Hearts => ("♥", "hearts"),
        };
        let rank = match self.value {
            11 => "J".to_string(),
            12 => "Q".to_string(),
            13 => "K".to_string(),
            14 => "A".to_string(),
            v => v.to_string(),
        };
        TableCard {
            id: self.id,
            label: format!("{}{}", rank, symbol),
            suit: suit.to_string(),
        }
    }
}

impl RoomGame for HeartsGame {
    const ID: &'static str = "hearts";
    const NAME: &'static str = "Hearts";
    const PLAYER_COUNTS: &'static [usize] = &[3, 4];

    type View = PlayerView;

    fn new_room(num_players: usize, human_players: Vec<usize>) -> Self {
        Self::new_with_human_players(num_players, human_players)
    }

    fn num_players(&self) -> usize {
        self.num_players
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
        let hand: Vec<TableCard> = self.hands[player].iter().map(|c| c.table_card()).collect();
        let legal_moves = self
            .moves_for(player)
            .into_iter()
            .map(|action| match action {
                CONFIRM_PASS => TableMove {
                    action,
                    label: "Pass these cards".to_string(),
                },
                UNDO_PASS => TableMove {
                    action,
                    label: "Undo".to_string(),
                },
                _ => TableMove::card(action, &hand),
            })
            .collect();
        let prompt = match (&self.state, self.pass_target(player)) {
            (State::Pass, Some(target)) => {
                let selected: Vec<String> = self.passed_cards[player]
                    .iter()
                    .map(|c| c.table_card().label)
                    .collect();
                format!(
                    "Pass {} cards to player {} (selected: {})",
                    PASS_COUNT,
                    target + 1,
                    if selected.is_empty() {
                        "none".to_string()
                    } else {
                        selected.join(" ")
                    }
                )
            }
            _ => "Play a card. The lowest score wins.".to_string(),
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
            last_trick: self.last_trick_winner.map(|winner| LastTrick {
                cards: self
                    .last_trick
                    .iter()
                    .map(|c| c.map(|c| c.table_card()))
                    .collect(),
                winner,
            }),
            scores: self.scores.clone(),
            legal_moves,
        }
    }

    fn try_room_move(&mut self, player: usize, action: i32) -> Result<(), String> {
        self.try_apply_move(player, action)
    }

    fn ai_move(&self, iterations: usize, threads: usize) -> i32 {
        get_mcts_move(self, iterations as i32, threads)
    }
}

impl ismcts::Game for HeartsGame {
    type Move = i32;
    type PlayerTag = usize;
    type MoveList = Vec<i32>;

    fn randomize_determination(&mut self, observer: Self::PlayerTag) {
        let rng = &mut thread_rng();
        let others: Vec<usize> = (0..self.num_players).filter(|p| *p != observer).collect();

        if self.state == State::Pass {
            // Nobody has seen anyone else's cards yet: redeal everything unseen
            let mut unseen: Vec<Card> = others
                .iter()
                .flat_map(|p| self.hands[*p].iter().chain(self.passed_cards[*p].iter()))
                .copied()
                .collect();
            unseen.shuffle(rng);
            for p in others {
                let selected = self.passed_cards[p].len();
                self.passed_cards[p] = unseen.split_off(unseen.len() - selected);
                let hand_size = self.hands[p].len();
                self.hands[p] = unseen.split_off(unseen.len() - hand_size);
            }
            return;
        }

        // The observer knows where the cards they passed went
        let known_ids: Vec<i32> = self.passed_cards[observer].iter().map(|c| c.id).collect();

        for &p1 in others.iter() {
            for &p2 in others.iter() {
                if p1 >= p2 {
                    continue;
                }
                let mut combined_voids = self.voids[p1].clone();
                combined_voids.extend(self.voids[p2].iter());

                let mut new_hands = vec![self.hands[p1].clone(), self.hands[p2].clone()];
                shuffle_and_divide_matching_cards(
                    |c: &Card| !known_ids.contains(&c.id) && !combined_voids.contains(&c.suit),
                    &mut new_hands,
                    rng,
                );
                self.hands[p1] = new_hands[0].clone();
                self.hands[p2] = new_hands[1].clone();
            }
        }
    }

    fn current_player(&self) -> Self::PlayerTag {
        self.current_player
    }

    fn next_player(&self) -> Self::PlayerTag {
        (self.current_player + 1) % self.num_players
    }

    fn available_moves(&self) -> Self::MoveList {
        if self.winner.is_some() {
            vec![]
        } else {
            self.get_moves()
        }
    }

    fn make_move(&mut self, mov: &Self::Move) {
        self.apply_move(*mov);
    }

    fn result(&self, player: Self::PlayerTag) -> Option<f64> {
        let points = self.last_hand_points.as_ref()?;
        self.winner?;
        // 0 points -> 1.0, all 26 points -> -1.0
        Some(1.0 - 2.0 * points[player] as f64 / POINTS_PER_HAND as f64)
    }
}

pub fn get_mcts_move(game: &HeartsGame, iterations: i32, parallel_threads: usize) -> i32 {
    let mut new_game = game.clone();
    // Simulated humans don't need confirm/undo steps
    new_game.human_players = vec![];
    // Evaluate a single hand
    new_game.single_hand = true;
    let mut ismcts = IsmctsHandler::new(new_game);
    let parallel_threads = parallel_threads.max(1);
    ismcts.run_iterations(
        parallel_threads,
        (iterations as f64 / parallel_threads as f64).max(1.0) as usize,
    );
    ismcts.best_move().expect("should have a move to make")
}

fn card_sorter(a: &Card, b: &Card) -> Ordering {
    a.suit.cmp(&b.suit).then(a.value.cmp(&b.value))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(suit: Suit, value: i32) -> Card {
        Card {
            id: suit as i32 * 13 + (value - 2),
            suit,
            value,
        }
    }

    fn play_random_game(num_players: usize, humans: Vec<usize>) -> HeartsGame {
        let mut game = HeartsGame::new_with_human_players(num_players, humans);
        let rng = &mut thread_rng();
        while game.winner.is_none() {
            // Any player who can move does so (humans may pass out of turn)
            let player = (0..num_players)
                .filter(|p| !game.moves_for(*p).is_empty())
                .collect::<Vec<usize>>()
                .choose(rng)
                .copied()
                .unwrap();
            let moves: Vec<i32> = game
                .moves_for(player)
                .into_iter()
                .filter(|m| *m != UNDO_PASS)
                .collect();
            game.try_apply_move(player, *moves.choose(rng).unwrap())
                .unwrap();
        }
        game
    }

    #[test]
    fn test_deck_sizes() {
        assert_eq!(HeartsGame::deck(4).len(), 52);
        let deck = HeartsGame::deck(3);
        assert_eq!(deck.len(), 51);
        assert!(!deck.contains(&card(Suit::Diamonds, 2)));
        for n in [3, 4] {
            let game = HeartsGame::new(n);
            let size = 52 / n;
            assert!(game.hands.iter().all(|h| h.len() == size));
        }
    }

    #[test]
    fn test_full_games() {
        for n in [3, 4] {
            for _ in 0..20 {
                let game = play_random_game(n, vec![0, 1]);
                let winner = game.winner.unwrap();
                assert!(game.scores.iter().any(|s| *s >= GAME_OVER_SCORE));
                assert!(game
                    .scores
                    .iter()
                    .enumerate()
                    .all(|(p, s)| p == winner || *s > game.scores[winner]));
            }
        }
    }

    #[test]
    fn test_pass_directions() {
        let mut game = HeartsGame::new(3);
        let directions: Vec<PassDirection> = (0..4)
            .map(|_| {
                let d = game.pass_direction;
                game.deal();
                d
            })
            .collect();
        assert_eq!(
            directions,
            vec![
                PassDirection::Left,
                PassDirection::Right,
                PassDirection::Hold,
                PassDirection::Left
            ]
        );
        assert_eq!(game.state, State::Pass);
        game.pass_direction = PassDirection::Right;
        assert_eq!(game.pass_target(0), Some(2));
    }

    #[test]
    fn test_passing() {
        let mut game = HeartsGame::new_with_human_players(4, vec![0, 2]);
        // CPUs pass first so they never wait on humans
        while !game.is_human(game.current_player) {
            let action = game.get_moves()[0];
            game.apply_move(action);
        }
        assert!(game.pass_confirmed[1] && game.pass_confirmed[3]);
        // Both humans can select cards in any order
        let picks: Vec<Vec<Card>> = [2, 0]
            .iter()
            .map(|p| game.hands[*p][..PASS_COUNT].to_vec())
            .collect();
        for (player, cards) in [2, 0].iter().zip(picks.iter()) {
            for c in cards {
                game.try_apply_move(*player, c.id).unwrap();
            }
            assert_eq!(game.moves_for(*player), vec![CONFIRM_PASS, UNDO_PASS]);
        }
        // Undo returns the cards to the hand
        game.try_apply_move(0, UNDO_PASS).unwrap();
        assert_eq!(game.hands[0].len(), 13);
        for c in picks[1].iter() {
            game.try_apply_move(0, c.id).unwrap();
        }
        game.try_apply_move(0, CONFIRM_PASS).unwrap();
        assert!(game.try_apply_move(0, CONFIRM_PASS).is_err());
        assert_eq!(game.state, State::Pass);
        game.try_apply_move(2, CONFIRM_PASS).unwrap();

        assert_eq!(game.state, State::Play);
        assert!(game.hands.iter().all(|h| h.len() == 13));
        // Passed left
        for c in picks[1].iter() {
            assert!(game.hands[1].contains(c));
        }
        assert_eq!(game.view_for(1).received_cards, picks[1]);
        // 2 of clubs leads
        assert_eq!(game.get_moves(), vec![card(Suit::Clubs, 2).id]);
    }

    #[test]
    fn test_play_rules() {
        let mut game = HeartsGame::new(4);
        game.state = State::Play;
        game.tricks_played = 0;
        game.lead_player = 0;
        game.current_player = 1;
        game.current_trick = vec![Some(card(Suit::Clubs, 2)), None, None, None];
        game.hands[1] = vec![
            card(Suit::Hearts, 5),
            card(Suit::Spades, QUEEN),
            card(Suit::Diamonds, 9),
        ];
        // No points on the first trick
        assert_eq!(game.get_moves(), vec![card(Suit::Diamonds, 9).id]);
        game.hands[1] = vec![card(Suit::Hearts, 5), card(Suit::Spades, QUEEN)];
        assert_eq!(game.get_moves().len(), 2);

        // Hearts can't be led until broken
        game.tricks_played = 3;
        game.current_trick = vec![None; 4];
        game.lead_player = 1;
        game.hands[1] = vec![card(Suit::Hearts, 5), card(Suit::Spades, 3)];
        assert_eq!(game.get_moves(), vec![card(Suit::Spades, 3).id]);
        game.hearts_broken = true;
        assert_eq!(game.get_moves().len(), 2);
        game.hearts_broken = false;
        game.hands[1] = vec![card(Suit::Hearts, 5)];
        assert_eq!(game.get_moves(), vec![card(Suit::Hearts, 5).id]);
    }

    #[test]
    fn test_trick_winner_and_points() {
        let mut game = HeartsGame::new(3);
        game.state = State::Play;
        game.lead_player = 1;
        game.current_trick = vec![
            Some(card(Suit::Spades, QUEEN)),
            Some(card(Suit::Hearts, 4)),
            Some(card(Suit::Hearts, 11)),
        ];
        assert_eq!(game.trick_winner(), 2);
        game.hands = vec![vec![card(Suit::Clubs, 3)]; 3];
        game.hand_points = vec![0; 3];
        game.end_trick();
        assert_eq!(game.hand_points, vec![0, 0, 15]);
        assert_eq!(game.current_player, 2);
        assert_eq!(game.last_trick_winner, Some(2));
        assert_eq!(game.last_trick_points, 15);
        assert_eq!(game.trick_count, 1);
    }

    #[test]
    fn test_trick_leader_while_playing() {
        let mut game = HeartsGame::new(4);
        game.state = State::Play;
        game.lead_player = 2;
        game.current_trick = vec![None; 4];
        assert_eq!(game.trick_leader(), None);
        assert_eq!(game.view_for(0).trick_leader, None);

        game.current_trick[2] = Some(card(Suit::Diamonds, 5));
        assert_eq!(game.trick_leader(), Some(2));
        // Off-suit cards never take the lead, however high
        game.current_trick[3] = Some(card(Suit::Spades, QUEEN));
        assert_eq!(game.trick_leader(), Some(2));
        game.current_trick[0] = Some(card(Suit::Diamonds, 9));

        let view = game.view_for(1);
        assert_eq!(view.trick_leader, Some(0));
        assert_eq!(view.trick_points, 13);
    }

    #[test]
    fn test_shoot_the_moon() {
        let mut game = HeartsGame::new(4);
        game.scores = vec![10, 20, 30, 40];
        game.hand_points = vec![0, 26, 0, 0];
        game.hands = vec![vec![]; 4];
        game.end_hand();
        assert_eq!(game.last_hand_points, Some(vec![26, 0, 26, 26]));
        assert_eq!(game.scores, vec![36, 20, 56, 66]);
    }

    #[test]
    fn test_tie_for_lowest_keeps_playing() {
        let mut game = HeartsGame::new(3);
        game.scores = vec![50, 50, 99];
        game.hand_points = vec![0, 0, 26];
        game.end_hand();
        // Shot the moon: 76, 76, 99 -> no one at 100
        assert_eq!(game.winner, None);
        game.scores = vec![50, 50, 95];
        game.hand_points = vec![3, 3, 20];
        game.end_hand();
        // 53, 53, 115: tied for lowest, so a new hand is dealt
        assert_eq!(game.winner, None);
        game.scores = vec![50, 60, 95];
        game.hand_points = vec![3, 3, 20];
        game.end_hand();
        assert_eq!(game.winner, Some(0));
    }

    #[test]
    fn test_view_hides_other_hands() {
        let game = HeartsGame::new_with_human_players(3, vec![0, 1, 2]);
        let view = game.view_for(1);
        let json = serde_json::to_string(&view).unwrap();
        for c in game.hands[0].iter().chain(game.hands[2].iter()) {
            assert!(!json.contains(&format!("\"id\":{},", c.id)));
        }
        assert_eq!(view.hand, game.hands[1]);
        assert_eq!(view.hand_sizes, vec![17, 17, 17]);
    }

    #[test]
    fn test_ai_moves() {
        for n in [3, 4] {
            // Passing
            let mut game = HeartsGame::new(n);
            while game.state != State::Pass {
                game.deal();
            }
            let action = get_mcts_move(&game, 200, 2);
            assert!(game.get_moves().contains(&action));

            // Trick play, with the AI seeing a human's passed cards
            let mut game = play_until_play(HeartsGame::new_with_human_players(n, vec![0]));
            game.human_players = vec![];
            for _ in 0..5 {
                let action = get_mcts_move(&game, 200, 2);
                assert!(game.get_moves().contains(&action));
                game.apply_move(action);
            }
        }
    }

    fn play_until_play(mut game: HeartsGame) -> HeartsGame {
        while game.state == State::Pass {
            let player = (0..game.num_players)
                .find(|p| !game.moves_for(*p).is_empty())
                .unwrap();
            let action = game.moves_for(player)[0];
            game.try_apply_move(player, action).unwrap();
        }
        game
    }
}
