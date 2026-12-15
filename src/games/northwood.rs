use rand::seq::SliceRandom;
use serde::{Deserialize, Serialize};

const SUITS: [&str; 4] = ["Claws", "Flowers", "Leaves", "Eyes"];
const STARS: [i32; 8] = [4, 3, 2, 1, 1, 2, 3, 4];

#[derive(Default, Serialize, Deserialize)]
struct Dialogue {
    deck: Vec<u8>,
    hand: Vec<u8>,
    discard: Vec<u8>,
    score: Vec<u8>,
}

impl Dialogue {
    fn deal() -> Self {
        let mut deck: Vec<_> = (0..32).collect();
        deck.shuffle(&mut rand::thread_rng());
        let hand = deck.split_off(24);
        Self {
            deck,
            hand,
            ..Self::default()
        }
    }

    fn finished(&self) -> bool {
        self.hand.is_empty() || self.deck.is_empty()
    }

    fn statement(&mut self) -> Option<u8> {
        let card = self.deck.pop()?;
        self.discard.push(card);
        Some(card)
    }

    fn can_respond(&self, card: u8, lead: u8) -> bool {
        self.hand.contains(&card)
            && (card / 8 == lead / 8 || !self.hand.iter().any(|c| c / 8 == lead / 8))
    }

    fn respond(&mut self, card: u8, lead: u8, trump: u8) -> Result<(), String> {
        if !self.can_respond(card, lead) {
            return Err("Choose a card from your hand and follow suit if possible".into());
        }
        self.hand.retain(|c| *c != card);
        if (card / 8 == lead / 8 && card > lead) || (card / 8 == trump && lead / 8 != trump) {
            self.score.push(card);
        } else {
            self.discard.push(card);
        }
        Ok(())
    }
}

use crate::room::{RoomGame, RoomStatus, Table, TableCard, TableMove};

const RANKS: [&str; 6] = ["Jack", "Queen", "King", "Prince", "Lady", "Baron"];
fn ruler(id: u8) -> String {
    format!(
        "{} of {}",
        RANKS[(id % 6) as usize],
        SUITS[(id / 6) as usize]
    )
}
fn card(id: u8) -> TableCard {
    let suit = SUITS[(id / 8) as usize];
    TableCard {
        id: id.into(),
        label: format!("{} {}", id % 8 + 1, suit),
        suit: suit.into(),
    }
}

#[derive(Clone, Copy, Serialize, Deserialize)]
enum Phase {
    Setup,
    Fief,
    Recruit,
    Before,
    Reply(u8),
    Effect(u8),
    Done,
}

#[derive(Serialize, Deserialize)]
pub struct Northwood {
    dialogue: Dialogue,
    phase: Phase,
    rulers: [u8; 8],
    allies: [u8; 4],
    substitutes: [Option<usize>; 4],
    visited: [Option<bool>; 8],
    spent: [bool; 8],
    exhausted: [bool; 4],
    fief: usize,
    candidates: Vec<u8>,
    remaining: usize,
    notice: String,
    tricks: usize,
    goal: i32,
    active: usize,
    delayed: bool,
}

impl Northwood {
    fn ally(&self, i: usize) -> u8 {
        self.substitutes[i]
            .map(|f| self.rulers[f])
            .unwrap_or(self.allies[i])
    }
    fn trump(&self) -> u8 {
        self.rulers[self.fief] / 6
    }
    fn points(&self) -> i32 {
        (0..8)
            .filter(|&i| self.visited[i] == Some(true))
            .map(|i| STARS[i])
            .sum()
    }
    fn draw(&mut self, n: usize) {
        for _ in 0..n {
            if let Some(c) = self.dialogue.deck.pop() {
                self.dialogue.hand.push(c);
            }
        }
    }
    fn finish(&mut self) {
        self.visited[self.fief] = Some(self.dialogue.score.len() == self.fief);
        self.notice = format!(
            "Fief {} ended with {} points.",
            self.fief,
            self.dialogue.score.len()
        );
        self.substitutes = [None; 4];
        self.exhausted = [false; 4];
        self.delayed = false;
        self.phase = if self.visited.iter().all(Option::is_some) {
            Phase::Done
        } else {
            self.dialogue = Dialogue::deal();
            Phase::Fief
        };
    }
    fn lead(&mut self) {
        if self.dialogue.finished() {
            self.finish()
        } else {
            self.phase = Phase::Reply(self.dialogue.statement().unwrap())
        }
    }
    fn choices(&self) -> Vec<TableMove> {
        let mut moves = Vec::new();
        match self.phase {
            Phase::Setup => {
                for mode in 0..2 {
                    for (i, goal) in [16, 18, 20].iter().enumerate() {
                        moves.push(TableMove::new(
                            100 + (mode * 3 + i) as i32,
                            format!(
                                "{} · {} stars",
                                if mode == 0 {
                                    "Introductory"
                                } else {
                                    "Full roster"
                                },
                                goal
                            ),
                        ))
                    }
                }
            }
            Phase::Fief => {
                let possible = self.points()
                    + (0..8)
                        .filter(|&i| self.visited[i].is_none())
                        .map(|i| STARS[i])
                        .sum::<i32>();
                if possible < self.goal {
                    moves.push(TableMove::new(
                        210,
                        "End game · victory target out of reach",
                    ));
                }
                for i in 0..8 {
                    if self.visited[i].is_none() {
                        moves.push(TableMove::new(
                            100 + i as i32,
                            format!(
                                "Visit {} · {} · {} stars",
                                i,
                                description(self.rulers[i]),
                                STARS[i]
                            ),
                        ))
                    }
                }
            }
            Phase::Recruit => {
                moves.push(TableMove::new(200, "Begin dialogues"));
                for f in 0..8 {
                    if self.visited[f] == Some(true) && !self.spent[f] {
                        for i in 0..4 {
                            if self.substitutes[i].is_none() {
                                moves.push(TableMove::new(
                                    100 + (4 * f + i) as i32,
                                    format!(
                                        "{} replaces {}",
                                        description(self.rulers[f]),
                                        description(self.allies[i])
                                    ),
                                ))
                            }
                        }
                    }
                }
            }
            Phase::Before => {
                moves.push(TableMove::new(200, "Reveal statement"));
                for i in 0..4 {
                    if !self.exhausted[i] {
                        moves.push(TableMove::new(
                            100 + i as i32,
                            format!("Use {}", description(self.ally(i))),
                        ))
                    }
                }
            }
            Phase::Reply(c) => {
                for &id in &self.dialogue.hand {
                    if self.dialogue.can_respond(id, c) {
                        moves.push(TableMove::new(id.into(), card(id).label))
                    }
                }
            }
            Phase::Effect(e) => {
                for &id in &self.candidates {
                    let label = match e {
                        18 | 21 => format!("Fief {}", id),
                        14 => SUITS[id as usize].into(),
                        22 => ruler(self.ally(id as usize)),
                        3 => {
                            if id == 0 {
                                "Stop".into()
                            } else {
                                "Draw".into()
                            }
                        }
                        23 | 24 if id == 32 => "Skip exchange".into(),
                        _ => card(id).label,
                    };
                    moves.push(TableMove::new(300 + i32::from(id), label))
                }
            }
            Phase::Done => {}
        }
        moves
    }
    fn pick(&mut self, e: u8, options: Vec<u8>) {
        self.candidates = options;
        if self.candidates.is_empty() {
            self.lead()
        } else {
            self.phase = Phase::Effect(e)
        }
    }
    fn remove(&mut self, c: u8) {
        self.dialogue.hand.retain(|&id| id != c)
    }
    fn discard(&mut self, c: u8) {
        self.remove(c);
        self.dialogue.discard.push(c)
    }
    fn ability(&mut self, e: u8) {
        let hand = self.dialogue.hand.clone();
        let d = &mut self.dialogue;
        match e {
            0 => self.draw(8usize.saturating_sub(hand.len())),
            1 => {
                for pile in [&mut d.deck, &mut d.discard, &mut d.score] {
                    if let Some(c) = pile.pop() {
                        d.hand.push(c)
                    }
                }
            }
            2 => {
                let high = hand.iter().map(|c| c % 8).max();
                return self.pick(
                    e,
                    hand.into_iter().filter(|c| Some(c % 8) == high).collect(),
                );
            }
            3 => {
                if let Some(c) = d.deck.pop() {
                    d.hand.push(c);
                    if c / 8 != self.trump() && !self.dialogue.deck.is_empty() {
                        return self.pick(e, vec![0, 1]);
                    }
                }
            }
            4 => {
                let low = hand.iter().map(|c| c % 8).min();
                return self.pick(e, hand.into_iter().filter(|c| Some(c % 8) == low).collect());
            }
            5 => return self.pick(e, hand),
            6 | 11 => {
                let trump = self.trump();
                return self.pick(
                    e,
                    hand.into_iter()
                        .filter(|c| if e == 6 { c / 8 == trump } else { c % 8 < 3 })
                        .collect(),
                );
            }
            7 => {
                if let Some(c) = d.score.pop() {
                    d.deck.push(c)
                }
            }
            8 => {
                return self.pick(
                    e,
                    hand.iter()
                        .copied()
                        .filter(|c| hand.iter().any(|b| b % 8 + c % 8 == 7))
                        .collect(),
                )
            }
            9 => {
                return self.pick(
                    e,
                    hand.iter()
                        .copied()
                        .filter(|c| hand.iter().any(|b| b != c && b % 8 == c % 8))
                        .collect(),
                )
            }
            10 => {
                let n = hand.len();
                return self.pick(
                    e,
                    hand.into_iter()
                        .filter(|c| usize::from(c % 8 + 1) == n)
                        .collect(),
                );
            }
            12 => {
                self.draw(2);
                self.remaining = 2;
                return self.pick(e, self.dialogue.hand.clone());
            }
            13 => {
                self.notice = format!(
                    "Top of deck: {}",
                    d.deck
                        .iter()
                        .rev()
                        .take(3)
                        .map(|&c| card(c).label)
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            }
            14 => return self.pick(e, (0..4).collect()),
            15 => {
                self.remaining = self.exhausted.iter().filter(|&&b| b).count();
                return self.pick(e, hand);
            }
            16 => {
                let before = hand.len();
                self.draw(2);
                self.remaining = self.dialogue.hand[before..]
                    .iter()
                    .map(|c| usize::from(c % 8 + 1))
                    .sum();
                return self.sum_choices();
            }
            17 => self.delayed = true,
            18 | 21 => {
                let open = (0..8).filter(|&i| i != self.fief && self.visited[i].is_none());
                let options: Vec<usize> = if e == 18 {
                    open.filter(|&i| i.abs_diff(self.fief) <= 2).collect()
                } else {
                    let v: Vec<_> = open.collect();
                    [
                        v.iter().copied().filter(|&i| i < self.fief).last(),
                        v.into_iter().find(|&i| i > self.fief),
                    ]
                    .into_iter()
                    .flatten()
                    .collect()
                };
                return self.pick(e, options.into_iter().map(|i| i as u8).collect());
            }
            19 => return self.ability(self.rulers[self.fief]),
            20 => {
                if let Some(&c) = d.deck.last() {
                    self.notice = format!("Exchange for {}", card(c).label);
                    return self.pick(e, hand);
                }
            }
            22 => {
                self.draw(1);
                return self.pick(
                    e,
                    (0..4)
                        .filter(|&i| self.exhausted[i] && i != self.active)
                        .map(|i| i as u8)
                        .collect(),
                );
            }
            23 => return self.exchange_choices(23),
            _ => unreachable!(),
        }
        self.lead()
    }
    fn exchange_choices(&mut self, e: u8) {
        let pile = if e == 23 {
            &self.dialogue.discard
        } else {
            &self.dialogue.score
        };
        let mut opts: Vec<_> = self
            .dialogue
            .hand
            .iter()
            .copied()
            .filter(|c| pile.last().is_some_and(|b| b % 8 == c % 8))
            .collect();
        opts.push(32);
        self.pick(e, opts)
    }
    fn sum_choices(&mut self) {
        let hand = &self.dialogue.hand;
        let mut opts = Vec::new();
        for &c in hand {
            let value = usize::from(c % 8 + 1);
            if value > self.remaining {
                continue;
            }
            let target = self.remaining - value;
            let mut sums = vec![false; target + 1];
            sums[0] = true;
            for &b in hand.iter().filter(|&&b| b != c) {
                let n = usize::from(b % 8 + 1);
                for i in (n..=target).rev() {
                    sums[i] |= sums[i - n]
                }
            }
            if sums[target] {
                opts.push(c)
            }
        }
        self.pick(16, opts)
    }
    fn effect(&mut self, e: u8, c: u8) {
        match e {
            2 | 6 | 11 | 25 => {
                if e == 2 {
                    self.remove(c);
                    self.dialogue.score.push(c)
                } else {
                    self.discard(c)
                }
                let opts = self
                    .candidates
                    .iter()
                    .copied()
                    .filter(|&b| b != c)
                    .collect();
                return self.pick(e, opts);
            }
            3 => {
                if c == 1 {
                    return self.ability(e);
                }
            }
            4 => {
                self.discard(c);
                self.draw(usize::from(c % 8 + 1))
            }
            5 => {
                let d = &mut self.dialogue;
                d.deck.retain(|b| {
                    if b % 8 == c % 8 {
                        d.hand.push(*b);
                        false
                    } else {
                        true
                    }
                });
                d.deck.shuffle(&mut rand::thread_rng())
            }
            8 => {
                self.discard(c);
                return self.pick(
                    26,
                    self.dialogue
                        .hand
                        .iter()
                        .copied()
                        .filter(|b| b % 8 + c % 8 == 7)
                        .collect(),
                );
            }
            9 => {
                self.discard(c);
                return self.ability(9);
            }
            10 | 26 => self.discard(c),
            12 | 15 => {
                self.discard(c);
                if e == 15 {
                    self.draw(1)
                }
                self.remaining -= 1;
                if self.remaining > 0 {
                    return self.pick(e, self.dialogue.hand.clone());
                }
            }
            14 => {
                self.draw(2);
                return self.pick(
                    25,
                    self.dialogue
                        .hand
                        .iter()
                        .copied()
                        .filter(|b| b / 8 == c)
                        .collect(),
                );
            }
            16 => {
                self.discard(c);
                self.remaining -= usize::from(c % 8 + 1);
                return self.sum_choices();
            }
            18 => self.rulers.swap(self.fief, c as usize),
            20 => {
                self.remove(c);
                let top = self.dialogue.deck.pop().unwrap();
                self.dialogue.hand.push(top);
                self.dialogue.deck.push(c)
            }
            21 => self.fief = c as usize,
            22 => self.exhausted[c as usize] = false,
            23 | 24 => {
                if c != 32 {
                    self.remove(c);
                    let d = &mut self.dialogue;
                    let pile = if e == 23 {
                        &mut d.discard
                    } else {
                        &mut d.score
                    };
                    d.hand.push(pile.pop().unwrap());
                    pile.push(c)
                }
                if e == 23 {
                    return self.exchange_choices(24);
                }
            }
            27 => {
                self.discard(c);
                return self.after_reply();
            }
            _ => unreachable!(),
        }
        self.lead()
    }
    fn after_reply(&mut self) {
        if self.dialogue.finished() {
            self.finish()
        } else {
            self.phase = Phase::Before
        }
    }
}

const ABILITIES: [&str; 24] = [
    "Draw up to a hand of eight",
    "Draw from deck, discard, then score",
    "Score all your highest cards",
    "Draw until trump or stop",
    "Discard a lowest card and draw its value",
    "Find all deck cards matching a hand card’s value",
    "Discard every trump",
    "Return the top score card to the deck",
    "Discard a pair totaling nine",
    "Discard duplicates until each value is unique",
    "Discard a card valued at your hand size",
    "Discard all ones, twos and threes",
    "Draw two and discard two",
    "Inspect the next three statements",
    "Name a suit, draw two, then discard that suit",
    "Discard and draw once plus once per other exhausted ally",
    "Draw two and discard their total value",
    "After responding draw on even or discard on odd",
    "Swap rulers within two fiefs",
    "Use the visiting ruler’s ability",
    "Exchange a hand card for the top deck card",
    "Move to the next unvisited fief in either direction",
    "Draw one and refresh another ally",
    "Optionally swap equal values with discard, then score",
];
fn description(id: u8) -> String {
    format!("{} ({})", ruler(id), ABILITIES[id as usize])
}

impl RoomGame for Northwood {
    const ID: &'static str = "northwood";
    const NAME: &'static str = "For Northwood!";
    const PLAYER_COUNTS: &'static [usize] = &[1];
    type View = serde_json::Value;
    fn new_room(_: usize, _: Vec<usize>) -> Self {
        Self {
            dialogue: Dialogue::default(),
            phase: Phase::Setup,
            rulers: [0; 8],
            allies: [0, 6, 12, 18],
            substitutes: [None; 4],
            visited: [None; 8],
            spent: [false; 8],
            exhausted: [false; 4],
            fief: 0,
            candidates: vec![],
            remaining: 0,
            notice: String::new(),
            tricks: 0,
            goal: 16,
            delayed: false,
            active: 0,
        }
    }
    fn num_players(&self) -> usize {
        1
    }
    fn room_status(&self) -> RoomStatus {
        RoomStatus {
            current_player: 0,
            current_is_human: true,
            game_over: matches!(self.phase, Phase::Done),
            trick_count: self.tricks,
        }
    }
    fn player_view(&self, _: usize) -> Self::View {
        if matches!(self.phase, Phase::Setup) {
            return serde_json::json!({});
        }
        let allies: Vec<_> = (0..4).map(|i| serde_json::json!({"name":ruler(self.ally(i)), "ability":ABILITIES[self.ally(i) as usize], "used":self.exhausted[i]})).collect();
        let fiefs: Vec<_> = (0..8).map(|i| serde_json::json!({"target":i, "ruler":description(self.rulers[i]), "stars":STARS[i], "status":match self.visited[i] { Some(true) if self.spent[i]=>"Friendly · favor spent",Some(true)=>"Friendly", Some(false)=>"Missed",None=>"Unvisited" }})).collect();
        serde_json::json!({"allies":allies,"fiefs":fiefs,"discard":self.dialogue.discard,"scorePile":self.dialogue.score,"deckSize":self.dialogue.deck.len()})
    }
    fn table(&self, _: usize) -> Table {
        let over = matches!(self.phase, Phase::Done);
        let d = &self.dialogue;
        let instruction = match self.phase {
            Phase::Setup => "Choose a setup and victory target".into(),
            Phase::Fief => "Choose an unvisited fief".into(),
            Phase::Recruit => "Choose substitutes or begin".into(),
            Phase::Before => "Use one ally or reveal the statement".into(),
            Phase::Reply(c) => format!("Respond to {}", card(c).label),
            Phase::Effect(e) => format!(
                "Resolve {}",
                match e {
                    24 => ABILITIES[23],
                    25 => ABILITIES[14],
                    26 => ABILITIES[8],
                    27 => ABILITIES[17],
                    _ => ABILITIES[e as usize],
                }
            ),
            Phase::Done => format!(
                "Finished with {} of {} required stars",
                self.points(),
                self.goal
            ),
        };
        let pile = |cards: &[u8]| {
            cards
                .iter()
                .map(|&c| card(c).label)
                .collect::<Vec<_>>()
                .join(", ")
        };
        let prompt = if matches!(self.phase, Phase::Setup | Phase::Done) {
            instruction
        } else {
            format!(
                "{} {} · {}. {} cards in deck. Discard (oldest first): [{}]. Score: [{}].",
                self.notice,
                instruction,
                if matches!(self.phase, Phase::Fief) {
                    "Choose your target".into()
                } else {
                    format!(
                        "Target {}, trump {}",
                        self.fief,
                        SUITS[self.trump() as usize]
                    )
                },
                d.deck.len(),
                pile(&d.discard),
                pile(&d.score)
            )
        };
        Table {
            game_over: over,
            winners: if over && self.points() >= self.goal {
                vec![0]
            } else {
                vec![]
            },
            prompt,
            hand: d.hand.iter().map(|&c| card(c)).collect(),
            trick: vec![match self.phase {
                Phase::Reply(c) => Some(card(c)),
                _ => None,
            }],
            scores: vec![self.points()],
            legal_moves: self.choices(),
            ..Table::default()
        }
    }
    fn try_room_move(&mut self, player: usize, action: i32) -> Result<(), String> {
        if player != 0 || !self.choices().iter().any(|m| m.action == action) {
            return Err("Illegal Northwood move".into());
        }
        match self.phase {
            Phase::Setup => {
                let mode = (action - 100) as usize;
                self.goal = [16, 18, 20][mode % 3];
                let mut chars: Vec<u8> = (0..24).collect();
                chars.shuffle(&mut rand::thread_rng());
                if mode < 3 {
                    self.rulers = chars
                        .into_iter()
                        .filter(|c| matches!(c % 6, 1 | 2))
                        .collect::<Vec<_>>()
                        .try_into()
                        .unwrap()
                } else {
                    let mut counts = [0; 4];
                    let mut i = 0;
                    for c in chars {
                        let suit = usize::from(c / 6);
                        match counts[suit] {
                            0 => self.allies[suit] = c,
                            1 | 2 => {
                                self.rulers[i] = c;
                                i += 1
                            }
                            _ => {}
                        }
                        counts[suit] += 1
                    }
                }
                self.dialogue = Dialogue::deal();
                self.phase = Phase::Fief
            }
            Phase::Fief if action == 210 => self.phase = Phase::Done,
            Phase::Fief => {
                self.fief = (action - 100) as usize;
                self.phase = Phase::Recruit;
                self.notice.clear()
            }
            Phase::Recruit if action == 200 => self.phase = Phase::Before,
            Phase::Recruit => {
                let id = (action - 100) as usize;
                self.substitutes[id % 4] = Some(id / 4);
                self.spent[id / 4] = true
            }
            Phase::Before if action == 200 => self.lead(),
            Phase::Before => {
                let i = (action - 100) as usize;
                self.active = i;
                self.exhausted[i] = true;
                self.notice.clear();
                self.ability(self.ally(i))
            }
            Phase::Effect(e) => self.effect(e, (action - 300) as u8),
            Phase::Reply(c) => {
                let response = action as u8;
                self.dialogue.respond(response, c, self.trump())?;
                self.tricks += 1;
                self.notice.clear();
                if self.delayed {
                    self.delayed = false;
                    if response % 2 == 1 {
                        self.draw(1)
                    } else if !self.dialogue.hand.is_empty() {
                        let opts = self.dialogue.hand.clone();
                        self.pick(27, opts);
                        return Ok(());
                    }
                }
                self.after_reply()
            }
            Phase::Done => unreachable!(),
        }
        Ok(())
    }
    fn ai_move(&self, _: usize, _: usize) -> i32 {
        self.choices().first().map_or(-1, |m| m.action)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::{rngs::StdRng, SeedableRng};

    #[test]
    fn final_statement_still_gets_a_response() {
        let mut game = Northwood::new_room(1, vec![0]);
        game.fief = 1;
        game.rulers[1] = 18;
        game.dialogue.hand = vec![2, 31];
        game.dialogue.deck = vec![1];
        game.phase = Phase::Before;
        game.try_room_move(0, 200).unwrap();
        assert!(game.try_room_move(0, 31).is_err());
        game.try_room_move(0, 2).unwrap();
        assert_eq!(game.visited[1], Some(true));
        assert_eq!(game.points(), 3);
        assert_eq!(game.dialogue.hand.len(), 8);
    }

    #[test]
    fn ability_can_end_visit_before_a_statement() {
        let mut game = Northwood::new_room(1, vec![0]);
        game.phase = Phase::Before;
        game.dialogue.hand = vec![1, 3];
        game.dialogue.deck = vec![8];
        game.try_room_move(0, 101).unwrap();
        game.try_room_move(0, 303).unwrap();
        game.try_room_move(0, 301).unwrap();
        assert_eq!(game.visited[0], Some(true));
        assert_eq!(game.tricks, 0);
    }

    #[test]
    fn complete_games_preserve_cards_and_legal_moves() {
        let mut rng = StdRng::seed_from_u64(17);
        for setup in 100..106 {
            for _ in 0..15 {
                let mut game = Northwood::new_room(1, vec![0]);
                game.try_room_move(0, setup).unwrap();
                for _ in 0..1500 {
                    let d = &game.dialogue;
                    let mut cards: Vec<_> = d
                        .hand
                        .iter()
                        .chain(&d.deck)
                        .chain(&d.discard)
                        .chain(&d.score)
                        .copied()
                        .collect();
                    cards.sort_unstable();
                    assert_eq!(cards, (0..32).collect::<Vec<_>>());
                    if game.room_status().game_over {
                        break;
                    }
                    let choices = game.table(0).legal_moves;
                    let continuing: Vec<_> = choices.iter().filter(|m| m.action != 210).collect();
                    let action = continuing.choose(&mut rng).unwrap().action;
                    game.try_room_move(0, action).unwrap();
                }
                assert!(game.room_status().game_over);
                assert!(game.visited.iter().all(Option::is_some));
            }
        }
    }
}
