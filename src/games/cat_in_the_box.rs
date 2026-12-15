use crate::room::{LastTrick, RoomGame, RoomStatus, Table, TableCard, TableMove};
use ismcts::IsmctsHandler;
use rand::{seq::SliceRandom, thread_rng};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

const COLORS: [&str; 4] = ["Red", "Blue", "Yellow", "Green"];
const PARADOX: i32 = 99;

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
enum Phase {
    Discard,
    Predict,
    Play,
    Finished,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct CatInTheBox {
    humans: Vec<usize>,
    hands: Vec<Vec<usize>>,
    discards: Vec<Option<usize>>,
    unseen: Vec<usize>,
    board: Vec<Vec<Option<usize>>>,
    voids: Vec<[bool; 4]>,
    bets: Vec<Option<i32>>,
    won: Vec<i32>,
    scores: Vec<i32>,
    delta: Vec<i32>,
    trick: Vec<Option<i32>>,
    last: Option<(Vec<Option<i32>>, usize)>,
    leader: usize,
    turn: usize,
    round: usize,
    completed: usize,
    phase: Phase,
    message: String,
}

impl Default for Phase {
    fn default() -> Self {
        Self::Discard
    }
}

fn rank(card: usize) -> usize {
    card / 5 + 1
}
fn observed(action: i32) -> TableCard {
    let color = COLORS[action as usize / 10];
    TableCard {
        id: action,
        label: format!("{} {}", color, action % 10),
        suit: color.into(),
    }
}

impl CatInTheBox {
    fn deal(&mut self) {
        let n = self.num_players();
        let ranks = [5, 6, 8, 9][n - 2];
        let size = if n == 5 { 9 } else { 10 };
        let mut deck: Vec<_> = (0..5 * ranks).collect();
        deck.shuffle(&mut thread_rng());
        self.hands = deck[..size * n]
            .chunks(size)
            .map(|cards| cards.to_vec())
            .collect();
        self.unseen = deck[size * n..].to_vec();
        self.board = vec![vec![None; ranks]; 4];
        if n == 2 {
            for c in self.unseen.drain(..3) {
                let col = rank(c) - 1;
                let row = (0..4)
                    .rev()
                    .find(|&r| self.board[r][col].is_none())
                    .unwrap();
                self.board[row][col] = Some(n);
            }
        }
        self.discards = vec![None; n];
        self.voids = vec![[false; 4]; n];
        self.bets = vec![None; n];
        self.won = vec![0; n];
        self.trick = vec![None; n];
        self.last = None;
        self.turn = self.round;
        self.leader = self.turn;
        self.phase = Phase::Discard;
    }

    fn moves(&self) -> Vec<i32> {
        let mut ranks: Vec<_> = self.hands[self.turn]
            .iter()
            .map(|&c| rank(c) as i32)
            .collect();
        ranks.sort_unstable();
        ranks.dedup();
        match self.phase {
            Phase::Finished => vec![],
            Phase::Discard => ranks,
            Phase::Predict if self.num_players() == 3 => vec![1, 3, 4],
            Phase::Predict => vec![1, 2, 3],
            Phase::Play => {
                let mut moves = Vec::new();
                for (suit, row) in self.board.iter().enumerate() {
                    if self.voids[self.turn][suit] {
                        continue;
                    }
                    for &r in &ranks {
                        if row[r as usize - 1].is_none() {
                            moves.push(suit as i32 * 10 + r);
                        }
                    }
                }
                if self.turn == self.leader
                    && self.board[0].iter().all(Option::is_none)
                    && moves.iter().any(|&a| a >= 10)
                {
                    moves.retain(|&a| a >= 10);
                }
                if moves.is_empty() {
                    moves.push(PARADOX);
                }
                moves
            }
        }
    }

    fn remove(&mut self, r: usize) -> usize {
        let hand = &mut self.hands[self.turn];
        let idx = hand.iter().position(|&c| rank(c) == r).unwrap();
        hand.swap_remove(idx)
    }

    fn play(&mut self, action: i32) {
        let p = self.turn;
        let n = self.num_players();
        let next = (p + 1) % n;
        match self.phase {
            Phase::Discard => {
                self.discards[p] = Some(self.remove(action as usize));
                self.turn = next;
                if next == self.leader {
                    self.phase = if n == 2 { Phase::Play } else { Phase::Predict };
                }
            }
            Phase::Predict => {
                self.bets[p] = Some(action);
                self.turn = next;
                if next == self.leader {
                    self.phase = Phase::Play;
                }
            }
            Phase::Play if action == PARADOX => self.finish(Some(p)),
            Phase::Play => {
                let suit = action as usize / 10;
                let r = action as usize % 10;
                self.remove(r);
                self.board[suit][r - 1] = Some(p);
                if let Some(lead) = self.trick[self.leader] {
                    if lead / 10 != suit as i32 {
                        self.voids[p][lead as usize / 10] = true;
                    }
                }
                self.trick[p] = Some(action);
                self.turn = next;
                if next == self.leader {
                    let lead = self.trick[self.leader].unwrap() / 10;
                    let winner = (0..n)
                        .max_by_key(|&seat| {
                            let a = self.trick[seat].unwrap();
                            (a / 10 == 0, a / 10 == lead, a % 10)
                        })
                        .unwrap();
                    self.won[winner] += 1;
                    self.completed += 1;
                    self.last = Some((std::mem::replace(&mut self.trick, vec![None; n]), winner));
                    self.turn = winner;
                    self.leader = winner;
                    if self.hands[p].len() == 1 {
                        self.finish(None);
                    }
                }
            }
            Phase::Finished => unreachable!(),
        }
    }

    fn group(&self, player: usize) -> i32 {
        let mut cells = std::collections::HashSet::new();
        for (row, line) in self.board.iter().enumerate() {
            for (col, &owner) in line.iter().enumerate() {
                if owner == Some(player) {
                    cells.insert((row as i32, col as i32 + self.offset(row)));
                }
            }
        }
        let mut largest = 0;
        while let Some(&start) = cells.iter().next() {
            let mut queue = vec![start];
            let mut size = 0;
            while let Some((r, c)) = queue.pop() {
                if cells.remove(&(r, c)) {
                    size += 1;
                    queue.extend([(r - 1, c), (r + 1, c), (r, c - 1), (r, c + 1)]);
                }
            }
            largest = largest.max(size);
        }
        largest
    }

    fn offset(&self, row: usize) -> i32 {
        if self.num_players() == 5 {
            3 - row as i32
        } else {
            0
        }
    }

    fn finish(&mut self, paradox: Option<usize>) {
        self.message = paradox.map_or_else(
            || format!("Round {} complete.", self.round + 1),
            |p| {
                let mut revealed: Vec<_> = self.hands[p].iter().map(|&card| rank(card)).collect();
                revealed.sort_unstable();
                format!(
                    "Round {} ended in a paradox for seat {}. Revealed hand: {revealed:?}.",
                    self.round + 1,
                    p + 1
                )
            },
        );
        for p in 0..self.num_players() {
            let won = self.won[p];
            self.delta[p] = if paradox == Some(p) {
                -won
            } else if self.bets[p] == Some(won) || (self.num_players() == 2 && won <= 4) {
                won + self.group(p)
            } else {
                won
            };
            self.scores[p] += self.delta[p];
        }
        self.round += 1;
        if self.round == self.num_players() {
            self.phase = Phase::Finished;
        } else {
            self.deal();
        }
    }
}

impl RoomGame for CatInTheBox {
    const ID: &'static str = "cat_in_the_box";
    const NAME: &'static str = "Cat in the Box";
    const PLAYER_COUNTS: &'static [usize] = &[2, 3, 4, 5];
    type View = Value;

    fn new_room(n: usize, humans: Vec<usize>) -> Self {
        let mut game = Self {
            humans,
            scores: vec![0; n],
            delta: vec![0; n],
            ..Self::default()
        };
        game.deal();
        game
    }
    fn num_players(&self) -> usize {
        self.scores.len()
    }
    fn room_status(&self) -> RoomStatus {
        RoomStatus {
            current_player: self.turn,
            game_over: self.phase == Phase::Finished,
            current_is_human: self.humans.contains(&self.turn),
            trick_count: self.completed,
        }
    }
    fn player_view(&self, player: usize) -> Value {
        let rows: Vec<_> = self
            .board
            .iter()
            .enumerate()
            .map(|(i, row)| json!({"color":COLORS[i],"offset":self.offset(i),"cells":row}))
            .collect();
        let players: Vec<_> = (0..self.num_players())
            .map(|p| {
                let colors: Vec<_> = COLORS
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| !self.voids[p][*i])
                    .map(|(_, c)| c)
                    .collect();
                json!({"prediction":self.bets[p],"won":self.won[p],"colors":colors})
            })
            .collect();
        json!({"hand":self.hands[player],"research":rows,"players":players,"message":self.message,"round":(self.round+1).min(self.num_players())})
    }
    fn table(&self, player: usize) -> Table {
        let legal_moves = if player == self.turn {
            self.moves()
                .into_iter()
                .map(|a| {
                    let label = match self.phase {
                        Phase::Discard => format!("Discard {a}"),
                        Phase::Predict => format!("Predict {a}"),
                        _ if a == PARADOX => "Declare paradox".into(),
                        _ => observed(a).label,
                    };
                    TableMove::new(a, label)
                })
                .collect()
        } else {
            vec![]
        };
        let mut hand = self.hands[player].clone();
        hand.sort_unstable();
        let cards = |trick: &[Option<i32>]| trick.iter().map(|a| a.map(observed)).collect();
        let best = self.scores.iter().zip(&self.delta).max();
        Table {
            current_player: self.turn,
            game_over: self.phase == Phase::Finished,
            winners: (0..self.num_players())
                .filter(|&p| {
                    self.phase == Phase::Finished && Some((&self.scores[p], &self.delta[p])) == best
                })
                .collect(),
            prompt: match self.phase {
                Phase::Discard => "Discard one card face down.",
                Phase::Predict => "Predict how many tricks you will win.",
                Phase::Play => "Choose a number and declare its color. Red is trump.",
                Phase::Finished => "Game complete.",
            }
            .into(),
            hand: hand
                .iter()
                .map(|&c| TableCard {
                    id: 100 + c as i32,
                    label: rank(c).to_string(),
                    suit: String::new(),
                })
                .collect(),
            trick: cards(&self.trick),
            last_trick: self.last.as_ref().map(|(t, w)| LastTrick {
                cards: cards(t),
                winner: *w,
            }),
            scores: self.scores.clone(),
            legal_moves,
        }
    }
    fn try_room_move(&mut self, player: usize, action: i32) -> Result<(), String> {
        if player != self.turn || !self.moves().contains(&action) {
            return Err("Illegal move".into());
        }
        self.play(action);
        Ok(())
    }
    fn ai_move(&self, iterations: usize, threads: usize) -> i32 {
        let mut game = self.clone();
        game.round = game.num_players() - 1;
        let mut search = IsmctsHandler::new(game);
        search.run_iterations(threads, (iterations / threads).max(1));
        search.best_move().unwrap()
    }
}

impl ismcts::Game for CatInTheBox {
    type Move = i32;
    type PlayerTag = usize;
    type MoveList = Vec<i32>;
    fn current_player(&self) -> usize {
        self.turn
    }
    fn next_player(&self) -> usize {
        (self.turn + 1) % self.num_players()
    }
    fn available_moves(&self) -> Vec<i32> {
        self.moves()
    }
    fn make_move(&mut self, m: &i32) {
        self.play(*m);
    }
    fn result(&self, p: usize) -> Option<f64> {
        (self.phase == Phase::Finished).then(|| self.delta[p] as f64 / 18.0)
    }
    fn randomize_determination(&mut self, observer: usize) {
        let mut pool = std::mem::take(&mut self.unseen);
        for p in 0..self.num_players() {
            if p != observer {
                pool.extend(&self.hands[p]);
                pool.extend(self.discards[p]);
            }
        }
        pool.shuffle(&mut thread_rng());
        for p in 0..self.num_players() {
            if p != observer {
                for c in &mut self.hands[p] {
                    *c = pool.pop().unwrap();
                }
                if self.discards[p].is_some() {
                    self.discards[p] = pool.pop();
                }
            }
        }
        self.unseen = pool;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn declaring_off_color_forfeits_the_led_color_and_breaks_trump() {
        let mut game = CatInTheBox::new_room(3, vec![]);
        game.phase = Phase::Play;
        game.hands = vec![vec![0, 5, 10]; 3];
        assert!(!game.moves().contains(&1));
        game.play(11);
        game.play(1);
        assert!(game.voids[1][1]);
        game.play(12);
        assert_eq!(game.turn, 1);
        assert_eq!(game.won, vec![0, 1, 0]);
        assert!(game.moves().contains(&2));
        assert!(!game.moves().contains(&13));
    }

    #[test]
    fn paradox_scores_the_partial_board_and_skips_the_unfinished_trick() {
        let mut game = CatInTheBox::new_room(3, vec![]);
        game.round = 2;
        game.phase = Phase::Play;
        game.bets = vec![Some(1), Some(3), Some(1)];
        game.won = vec![1, 3, 0];
        game.voids[0] = [true; 4];
        game.board[0][0] = Some(1);
        game.board[1][0] = Some(1);
        game.board[2][1] = Some(1);
        assert_eq!(game.moves(), vec![PARADOX]);
        game.play(PARADOX);
        assert_eq!(game.scores, vec![-1, 5, 0]);
        assert!(game.room_status().game_over);
        assert_eq!(game.table(0).winners, vec![1]);
    }

    #[test]
    fn five_player_groups_follow_the_staggered_grid() {
        let mut game = CatInTheBox::new_room(5, vec![]);
        game.board[0][0] = Some(0);
        game.board[1][1] = Some(0);
        game.board[2][1] = Some(0);
        assert_eq!(game.group(0), 2);
    }
}
