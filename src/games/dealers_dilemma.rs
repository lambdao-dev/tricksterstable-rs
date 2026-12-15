/*
Game: Dealer's Dilemma
Designer: Shreesh Bhat
BoardGameGeek: https://boardgamegeek.com/boardgame/378945/dealers-dilemma
*/

use colored::Colorize;
use enum_iterator::{all, Sequence};
use ismcts::IsmctsHandler;
use rand::seq::SliceRandom;
use rand::thread_rng;
use serde::{Deserialize, Serialize};
use std::cmp::{min, Ordering};
use std::collections::{HashMap, HashSet};
use std::mem;

use crate::room::{LastTrick, RoomGame, RoomStatus, Table, TableCard, TableMove};
use crate::utils::shuffle_and_divide_matching_cards;

/// Play offsets (each possible action has a unique ID)
// 0-35 - 36 cards 2 3 4 5 6 7 8 9 10 in 4 suits (for playing)
pub const DEALER_SELECT_CARD: i32 = 36; // 36 - left card, 37 - right card (trump selection)
pub const TRUMP_SELECT: i32 = 38;
pub const TRUMP: i32 = 38;
pub const NO_TRUMP: i32 = 39;
pub const BID_CARD_OFFSET: i32 = 40; // 40-76 cards 2 3 4 5 6 7 8 9 10 in 4 suits (for bidding)
pub const BID_TYPE_OFFSET: i32 = 77; // 77-80 Easy, Top, Difference, Zero
pub const BID_TYPE_EASY: i32 = 77;
pub const BID_TYPE_TOP: i32 = 78;
pub const BID_TYPE_DIFFERENCE: i32 = 79;
pub const BID_TYPE_ZERO: i32 = 80;

fn color_suit(suit: Option<Suit>, string: String) -> String {
    if !cfg!(windows) {
        match suit {
            Some(Suit::Red) => string.red().to_string(),
            Some(Suit::Blue) => string.blue().to_string(),
            Some(Suit::Yellow) => string.yellow().to_string(),
            Some(Suit::Green) => string.green().to_string(),
            _ => string,
        }
    } else {
        string
    }
}

pub fn print_suit(suit: Option<Suit>) -> String {
    let string = if let Some(suit) = suit {
        match suit {
            Suit::Red => "♥".to_string(),
            Suit::Blue => "♣".to_string(),
            Suit::Yellow => "♦".to_string(),
            Suit::Green => "♠".to_string(),
        }
    } else {
        "?".to_string()
    };
    color_suit(suit, string)
}

pub fn print_card(card: Card, prefix_id: bool) -> String {
    let string = format!(
        "{}{}",
        color_suit(Some(card.suit), card.value.to_string()),
        print_suit(Some(card.suit))
    );
    if !prefix_id {
        return string;
    }
    format!("{}: {}", card.id, string)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Sequence, Serialize, Deserialize, Eq)]
#[serde(rename_all = "camelCase")]
pub enum State {
    #[default]
    Play, // trick taking, must follow
    BidType,      // the type of bid the player is selecting
    BidCard, // each player bids by putting 2 cards from their hand onto the table in front of them
    DealerSelect, // the Dealer picks one of the cards into their hand
    TrumpSelect, // the Dealer selects if there will be trump or no trump
             // (no trump only possible when both cards have the same suit)
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, Eq)]
#[serde(rename_all = "camelCase")]
pub enum BidType {
    #[default]
    Easy,
    Top,
    Difference,
    Zero,
}

impl BidType {
    fn score_for_tricks(&self, bid_cards: [Option<Card>; 2], tricks: i32) -> i32 {
        match self {
            BidType::Easy => {
                let faceup_card = bid_cards[0];
                let facedown_card = bid_cards[1];
                let lowest_bid = min(facedown_card.unwrap().value, faceup_card.unwrap().value);
                match tricks {
                    // tricks won is equal to the revealed card: score 4 points
                    _ if tricks == faceup_card.unwrap().value => 4,
                    // tricks won is equal to the hidden card: score 2 points
                    _ if tricks == facedown_card.unwrap().value => 2,
                    // -1 point per trick missed from your lowest bid value
                    _ => -(lowest_bid - tricks).abs(),
                }
            }
            BidType::Top => {
                let faceup_card = bid_cards[0];
                match tricks {
                    // tricks won is equal to your bid: score 8 points
                    _ if tricks == faceup_card.unwrap().value => 8,
                    // -2 points per trick missed from your bid value.
                    _ => (tricks - faceup_card.unwrap().value).abs() * -2,
                }
            }
            BidType::Difference => {
                let faceup_card = bid_cards[0];
                let sideways_card = bid_cards[1];
                let bid = (faceup_card.unwrap().value - sideways_card.unwrap().value).abs();
                match tricks {
                    // tricks won is equal to your bid: score 8 points.
                    _ if tricks == bid => 8,
                    // -2 points per trick missed from your bid value
                    _ => (tricks - bid).abs() * -2,
                }
            }
            BidType::Zero => match tricks {
                _ if tricks == 0 => 6,
                _ => tricks * -2,
            },
        }
    }

    fn bid_display(&self, bid_cards: [Option<Card>; 2], show_second_easy_bid: bool) -> String {
        match self {
            BidType::Easy => {
                let faceup_card = bid_cards[0].unwrap();
                let facedown_card = bid_cards[1].unwrap();
                if show_second_easy_bid {
                    format!("{} or {}", faceup_card.value, facedown_card.value)
                } else {
                    format!("{} or ?", faceup_card.value)
                }
            }
            BidType::Top => {
                let top_card = bid_cards[0].unwrap();
                format!("{}", top_card.value)
            }
            BidType::Difference => {
                let faceup_card = bid_cards[0];
                let sideways_card = bid_cards[1];
                let bid = (faceup_card.unwrap().value - sideways_card.unwrap().value).abs();
                format!("{}", bid)
            }
            BidType::Zero => "0".to_string(),
        }
    }

    fn bid_display_detailed(&self, bid_cards: [Option<Card>; 2]) -> String {
        match self {
            BidType::Easy => {
                let faceup_card = bid_cards[0].unwrap();
                let facedown_card = bid_cards[1].unwrap();
                format!(
                    "Easy bid {} (+4) or {} (+2)",
                    faceup_card.value, facedown_card.value
                )
            }
            BidType::Top => {
                let top_card = bid_cards[0].unwrap();
                format!("Top bid {} (+8)", top_card.value)
            }
            BidType::Difference => {
                let faceup_card = bid_cards[0];
                let sideways_card = bid_cards[1];
                let bid = (faceup_card.unwrap().value - sideways_card.unwrap().value).abs();
                format!("Difference bid {} (+8)", bid)
            }
            BidType::Zero => "Zero bid (+6)".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Eq)]
#[serde(rename_all = "camelCase")]
struct BidOption {
    id: i32,
    description: String,
}

#[derive(
    Debug,
    PartialOrd,
    Ord,
    Clone,
    Copy,
    Sequence,
    Default,
    Serialize,
    Deserialize,
    Hash,
    PartialEq,
    Eq,
)]
#[serde(rename_all = "camelCase")]
pub enum Suit {
    #[default]
    Red,
    Blue,
    Yellow,
    Green,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Hash, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Card {
    pub id: i32,
    pub value: i32,
    pub suit: Suit,
}

fn suit_to_id(suit: Suit) -> i32 {
    match suit {
        Suit::Blue => -1,
        Suit::Green => -2,
        Suit::Yellow => -3,
        Suit::Red => -4,
    }
}

pub fn move_offset(state: State, card: &Card) -> i32 {
    match state {
        State::Play => card.id,
        State::BidCard => card.id + BID_CARD_OFFSET,
        State::DealerSelect => DEALER_SELECT_CARD,
        State::TrumpSelect => TRUMP_SELECT,
        State::BidType => unreachable!(),
    }
}
fn card_offset(state: State, offset: i32) -> i32 {
    match state {
        State::Play => offset,
        State::BidCard => offset - BID_CARD_OFFSET,
        State::DealerSelect => offset - DEALER_SELECT_CARD,
        State::TrumpSelect => offset - TRUMP_SELECT,
        State::BidType => unreachable!(),
    }
}

fn offset_to_bid_type(bid_id: i32) -> BidType {
    match bid_id {
        BID_TYPE_EASY => BidType::Easy,
        BID_TYPE_TOP => BidType::Top,
        BID_TYPE_ZERO => BidType::Zero,
        BID_TYPE_DIFFERENCE => BidType::Difference,
        _ => unreachable!(),
    }
}

pub fn deck() -> Vec<Card> {
    let mut deck: Vec<Card> = vec![];
    let mut id = 0;
    for suit in all::<Suit>() {
        for value in 1..10 {
            deck.push(Card {
                id,
                value: value + 1,
                suit,
            });
            id += 1;
        }
    }
    deck.shuffle(&mut thread_rng());
    deck
}

#[derive(Debug, Clone, Copy, Sequence, Default, Serialize, Deserialize, Hash, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ChangeType {
    #[default]
    Deal,
    Play,
    TricksToWinner,
    Shuffle,
    Score,
    ShowPlayable,
    HidePlayable,
    OptionalPause,
    ShowWinningCard,
    GameOver,
    DealerSelect, // location for cards to be selected by dealer
    Reorder,      // reordering human player's hand
    Trump,        // trump selection
    Bid,          // player bids a card
    BidDisplay,   // system sends bid string
    BidOptions,   // system sends bid options to be displayed in a dialog
    Message,      // message to display to the user
}

#[derive(Debug, Clone, Copy, Sequence, Default, Serialize, Deserialize, Hash, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
enum Location {
    #[default]
    Deck,
    Hand,
    Play,         // each players play location
    Bid, // each player bids by putting 2 cards from their hand onto the table in front of them
    DealerSelect, // the Dealer takes the remaining 2 cards and places them face up for everyone to see.
    TricksTaken,  // trick counter
    Score,        // score counter
    Trump,        // trump selection
    Reorder,      // reordering a hand
    BidDisplay,   // display of bid e.g. / 3 or ?
    BidOptions,   // display a dialog for bid options
    Message,      // message to display to the user
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    pub change_type: ChangeType,
    message: Option<String>,
    player: i32,
    object_id: i32,
    source_offset: i32,
    dest: Location,
    dest_offset: i32,
    tricks_taken: i32,
    start_score: i32,
    end_score: i32,
    hand_offset: i32,
    length: i32,
    cards_remaining: i32,
    pub faceup: Option<bool>,
    bid_display: String,
    bid_options: Option<Vec<BidOption>>,
    round: i32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Game {
    action_size: i32,
    pub hands: [Vec<Card>; 3],
    pub changes: Vec<Vec<Change>>,
    pub human_player: [bool; 3],
    pub tricks_taken: [i32; 3],
    pub trump_card: Option<Card>, // used to roll back changes
    pub bids: [Option<BidType>; 3],
    pub bid_cards: [[Option<Card>; 2]; 3],
    pub current_trick: [Option<Card>; 3],
    pub dealer_select: Vec<Card>,
    pub lead_suit: Option<Suit>,
    pub trump_suit: Option<Suit>,
    pub round: i32,
    pub scores_this_hand: [i32; 3],
    pub scores: [i32; 3],
    pub voids: [HashSet<Suit>; 3],
    pub current_player: i32,
    pub winner: Option<i32>,
    pub dealer: i32,
    pub state: State,
    lead_player: i32,
    #[serde(default)]
    pub no_changes: bool,
    // Tricks completed this game
    #[serde(default)]
    pub trick_count: usize,
    // The last completed trick and who won it
    #[serde(default)]
    pub last_trick: Option<([Option<Card>; 3], usize)>,
}

impl Game {
    /// Factory to create a default game
    pub fn new() -> Game {
        let game = Game {
            dealer: 2,
            current_player: 2,
            ..Default::default()
        };
        let mut game = game.deal();
        game.scores = [0, 0, 0];
        game.scores_this_hand = [0, 0, 0];
        if !game.no_changes {
            game.changes.push(show_playable(&game));
        }
        game
    }
    // Skip adding changes which are used to manipulate the UI
    // This is used to increase the speed of simulations
    pub fn with_no_changes(self: &mut Game) {
        self.no_changes = true;
    }

    pub fn deal(self: Game) -> Self {
        let mut new_game = self.clone();
        new_game.trump_card = None;
        new_game.state = State::DealerSelect;
        new_game.round = self.round + 1;
        new_game.bids = [None, None, None];
        new_game.bid_cards = [[None, None], [None, None], [None, None]];
        new_game.trump_suit = None;
        new_game.lead_suit = None;
        new_game.current_trick = [None, None, None];
        new_game.tricks_taken = [0, 0, 0];
        new_game.hands = [vec![], vec![], vec![]];
        new_game.dealer = (new_game.dealer + 1) % 3;
        new_game.current_player = new_game.dealer;
        new_game.voids = [HashSet::new(), HashSet::new(), HashSet::new()];
        let mut cards = deck();
        let deal_index: usize = new_game.changes.len();
        let reorder_index = deal_index + 1;
        if !new_game.no_changes {
            new_game.changes.push(vec![]); // deal_index
            new_game.changes.push(vec![]); // reorder_index
        }
        new_game.hands = [vec![], vec![], vec![]];
        new_game.dealer_select = vec![];

        for y in 0..12 {
            for player in 0..3 {
                let card = cards.pop().expect("cards should be available here");
                if player == new_game.dealer && (y == 10 || y == 11) {
                    new_game.dealer_select.push(card);
                    if !new_game.no_changes {
                        new_game.changes[deal_index].push(Change {
                            change_type: ChangeType::DealerSelect,
                            object_id: card.id,
                            dest: Location::DealerSelect,
                            dest_offset: y,
                            player,
                            hand_offset: y - 10, // 0 for left card 1 for right card
                            length: 2,
                            ..Default::default()
                        });
                    }
                } else {
                    if !new_game.no_changes {
                        new_game.changes[deal_index].push(Change {
                            change_type: ChangeType::Deal,
                            object_id: card.id,
                            dest: Location::Hand,
                            dest_offset: player,
                            player,
                            hand_offset: y,
                            length: if player == new_game.dealer { 10 } else { 12 },
                            ..Default::default()
                        });
                    }
                    new_game.hands[player as usize].push(card);
                }
            }
        }

        new_game.hands[0].sort_by(card_sorter);
        if !new_game.no_changes {
            new_game.changes[reorder_index].append(&mut reorder_hand(0, &new_game.hands[0]));
            new_game.changes.push(show_playable(&new_game));
        }
        new_game
    }

    pub fn clone_and_apply_move(self: Game, action: i32) -> Self {
        let mut new_game: Game = self.clone();

        // reset only after a move is made in the next round
        new_game.scores_this_hand = [0, 0, 0];

        // card from player to table or discard to draw deck
        new_game.changes = vec![vec![]];

        let mut moves = self.get_moves();
        moves.push(-1); // undo

        if !moves.contains(&action) {
            return new_game;
        }

        match new_game.state {
            State::BidType => {
                if action == -1 {
                    // Undo the bid for the human player

                    let bid_cards = new_game.bid_cards[new_game.current_player as usize];
                    for bid_card in bid_cards.iter().flatten() {
                        new_game.hands[new_game.current_player as usize].push(*bid_card);
                    }
                    if !self.no_changes {
                        new_game.hands[0].sort_by(card_sorter);
                        new_game.changes[0].append(&mut reorder_hand(0, &new_game.hands[0]));
                    }

                    if new_game.current_player == new_game.dealer {
                        new_game.hands[0].retain(|c| {
                            c.id != new_game.dealer_select[0].id
                                && c.id != new_game.dealer_select[1].id
                        });
                        new_game.trump_suit = None;
                        new_game.trump_card = None;
                        if !self.no_changes {
                            // hide trump card
                            new_game.changes[0].push(Change {
                                change_type: ChangeType::Trump,
                                object_id: -100,
                                dest: Location::Trump,
                                ..Default::default()
                            });
                            for (offset, card) in new_game.dealer_select.iter().enumerate() {
                                new_game.changes[0].push(Change {
                                    change_type: ChangeType::DealerSelect,
                                    object_id: card.id,
                                    dest: Location::DealerSelect,
                                    dest_offset: offset as i32,
                                    player: 0_i32,
                                    hand_offset: offset as i32,
                                    length: 2,
                                    ..Default::default()
                                });
                            }
                            new_game.hands[0].sort_by(card_sorter);
                            new_game.changes[0].append(&mut reorder_hand(0, &new_game.hands[0]));
                        }
                    }

                    new_game.bid_cards[new_game.current_player as usize] = [None, None];
                    new_game.bids[new_game.current_player as usize] = None;
                    new_game.state = State::BidCard;

                    if new_game.current_player == new_game.dealer {
                        new_game.state = State::DealerSelect;
                    }
                    if !self.no_changes {
                        new_game.changes.push(show_playable(&new_game));
                    }

                    return new_game;
                }
                new_game.bids[new_game.current_player as usize] = Some(offset_to_bid_type(action));
                new_game.changes[0].push(Change {
                    change_type: ChangeType::BidDisplay,
                    object_id: -1,
                    source_offset: new_game.current_player,
                    dest: Location::BidDisplay,
                    player: new_game.current_player,
                    bid_display: new_game.bids[new_game.current_player as usize]
                        .unwrap()
                        .bid_display(
                            new_game.bid_cards[new_game.current_player as usize],
                            new_game.human_player[new_game.current_player as usize],
                        ),
                    ..Default::default()
                });
                if new_game.bids[new_game.current_player as usize] != Some(BidType::Easy) {
                    new_game.changes[0].push(Change {
                        change_type: ChangeType::Bid,
                        object_id: new_game.bid_cards[new_game.current_player as usize][1]
                            .unwrap()
                            .id,
                        source_offset: new_game.current_player,
                        dest: Location::Bid,
                        dest_offset: 1,
                        player: new_game.current_player,
                        faceup: Some(true), // non-easy bid cards are all face up
                        ..Default::default()
                    });
                }
                new_game.state = State::BidCard;
                new_game.current_player = (new_game.current_player + 1) % 3;
                if new_game.bids[new_game.current_player as usize].is_some() {
                    // next player has already bid - they must be the dealer and it must be the next
                    // player's lead because the dealer's lead card was already played
                    new_game.current_player = (new_game.current_player + 1) % 3;
                    new_game.state = State::Play;
                }
                if !self.no_changes {
                    new_game.changes.push(show_playable(&new_game));
                }
                new_game
            }
            State::TrumpSelect => {
                new_game.state = State::BidCard;
                match action {
                    NO_TRUMP => new_game,
                    _ => {
                        new_game.trump_suit = Some(new_game.trump_card.unwrap().suit);
                        if !new_game.no_changes {
                            new_game.changes[0].push(Change {
                                change_type: ChangeType::Trump,
                                object_id: suit_to_id(new_game.trump_card.unwrap().suit),
                                dest: Location::Trump,
                                ..Default::default()
                            });
                        }

                        new_game
                    }
                }
            }
            State::DealerSelect => {
                let card_to_hand: Card;
                let card_to_play: Card;
                if action == DEALER_SELECT_CARD {
                    card_to_hand = new_game.dealer_select[0];
                    card_to_play = new_game.dealer_select[1];
                } else {
                    card_to_hand = new_game.dealer_select[1];
                    card_to_play = new_game.dealer_select[0];
                }

                new_game.trump_card = Some(card_to_hand);

                new_game.hands[new_game.current_player as usize].push(card_to_hand);

                if !new_game.no_changes && !new_game.human_player[new_game.current_player as usize]
                {
                    // Add a label which mentions which player picked trump
                    let player_name = match new_game.current_player {
                        1 => "West",
                        2 => "East",
                        _ => "South",
                    };
                    new_game.changes[0].push(Change {
                        change_type: ChangeType::Message,
                        message: Some(format!("{} selected a card", player_name)),
                        object_id: -1,
                        dest: Location::Message,
                        ..Default::default()
                    });
                    // highlight card CPU player selected to move to their hand and wait for input
                    new_game.changes[0].push(Change {
                        change_type: ChangeType::ShowWinningCard,
                        object_id: card_to_hand.id,
                        dest: Location::Play,
                        ..Default::default()
                    });
                    new_game.changes[0].push(Change {
                        change_type: ChangeType::OptionalPause,
                        object_id: 0,
                        dest: Location::Play,
                        ..Default::default()
                    });
                    // clear message
                    new_game.changes[0].push(Change {
                        message: None,
                        change_type: ChangeType::Message,
                        object_id: -1,
                        dest: Location::Message,
                        ..Default::default()
                    });
                }

                if !new_game.no_changes && new_game.human_player[new_game.current_player as usize] {
                    // clear message
                    new_game.changes[0].push(Change {
                        change_type: ChangeType::Message,
                        message: None,
                        object_id: -1,
                        dest: Location::Message,
                        ..Default::default()
                    });
                    new_game.hands[0].sort_by(card_sorter);
                    new_game.changes[0].append(
                        reorder_hand(
                            new_game.current_player,
                            &new_game.hands[new_game.current_player as usize],
                        )
                        .as_mut(),
                    );
                }

                new_game.current_trick[new_game.current_player as usize] = Some(card_to_play);
                new_game.lead_suit = Some(card_to_play.suit);
                new_game.state = State::BidCard;
                if !self.no_changes {
                    new_game.changes[0].push(Change {
                        change_type: ChangeType::Play,
                        object_id: card_to_play.id,
                        source_offset: new_game.current_player,
                        dest: Location::Play,
                        dest_offset: new_game.current_player,
                        player: new_game.current_player,
                        ..Default::default()
                    });
                    new_game.changes[0].append(
                        reorder_hand(
                            new_game.current_player,
                            &new_game.hands[new_game.current_player as usize],
                        )
                        .as_mut(),
                    );
                    new_game.changes.push(show_playable(&new_game));
                }

                if card_to_hand.suit == card_to_play.suit {
                    // player can select trump or no trump
                    new_game.state = State::TrumpSelect;
                    if new_game.human_player[new_game.current_player as usize] {
                        new_game.changes[0].push(Change {
                            change_type: ChangeType::BidOptions,
                            object_id: -1, // No specific card associated with this change
                            player: new_game.current_player,
                            dest: Location::BidOptions,
                            bid_options: Some(vec![
                                BidOption {
                                    id: NO_TRUMP,
                                    description: "No trump".to_string(),
                                },
                                BidOption {
                                    id: TRUMP,
                                    description: "Trump".to_string(),
                                },
                            ]),
                            ..Default::default()
                        });
                    }
                } else {
                    new_game.trump_suit = Some(card_to_hand.suit);
                    if !new_game.no_changes {
                        new_game.changes[0].push(Change {
                            change_type: ChangeType::Trump,
                            object_id: suit_to_id(new_game.trump_card.unwrap().suit),
                            dest: Location::Trump,
                            ..Default::default()
                        });
                    }
                    new_game.state = State::BidCard;
                }

                new_game
            }
            State::BidCard => {
                let card_id = card_offset(new_game.state, action);
                let card = &new_game.hands[new_game.current_player as usize]
                    .iter()
                    .find(|c| c.id == card_id)
                    .expect("this card has to be in the player's hand")
                    .clone();
                new_game.hands[new_game.current_player as usize].retain(|c| c.id != card_id);
                let bid_index: usize;
                if new_game.bid_cards[new_game.current_player as usize][0].is_none() {
                    bid_index = 0;
                } else if new_game.bid_cards[new_game.current_player as usize][1].is_none() {
                    bid_index = 1;
                } else {
                    panic!("player has already bid two cards!")
                }

                new_game.bid_cards[new_game.current_player as usize][bid_index] = Some(*card);

                if !self.no_changes {
                    let faceup = if bid_index == 1
                        && !new_game.human_player[new_game.current_player as usize]
                    {
                        Some(false)
                    } else {
                        None
                    };
                    new_game.changes[0].push(Change {
                        change_type: ChangeType::Bid,
                        object_id: card.id,
                        source_offset: new_game.current_player,
                        dest: Location::Bid,
                        dest_offset: bid_index as i32,
                        player: new_game.current_player,
                        faceup,
                        ..Default::default()
                    });
                    new_game.changes[0].append(
                        reorder_hand(
                            new_game.current_player,
                            &new_game.hands[new_game.current_player as usize],
                        )
                        .as_mut(),
                    );
                    let mut new_changes = show_playable(&new_game);
                    new_game.changes[0].append(&mut new_changes);
                }

                if bid_index == 1 {
                    // player just finished bidding
                    // Transition to BidType state only after both bid cards have been selected
                    new_game.state = State::BidType;
                    // If the current player is human, add a change with bid options
                    if new_game.human_player[new_game.current_player as usize] {
                        // clear message
                        new_game.changes[0].push(Change {
                            message: None,
                            change_type: ChangeType::Message,
                            object_id: -1,
                            dest: Location::Message,
                            ..Default::default()
                        });
                        let moves = new_game.get_moves();
                        new_game.changes[0].push(Change {
                            change_type: ChangeType::BidOptions,
                            object_id: -1, // No specific card associated with this change
                            player: new_game.current_player,
                            dest: Location::BidOptions,
                            bid_options: Some(bid_options(
                                new_game.bid_cards[new_game.current_player as usize],
                                moves,
                            )),
                            ..Default::default()
                        });
                    }
                } else if new_game.human_player[new_game.current_player as usize] {
                    new_game.changes.push(vec![Change {
                        message: Some("Select your secondary bid card".to_string()),
                        change_type: ChangeType::Message,
                        object_id: -1,
                        dest: Location::Message,
                        ..Default::default()
                    }]);
                }

                new_game
            }
            State::Play => {
                let card_id = card_offset(new_game.state, action);
                let card = &new_game.hands[new_game.current_player as usize]
                    .iter()
                    .find(|c| c.id == card_id)
                    .expect("this card has to be in the player's hand")
                    .clone();
                new_game.hands[new_game.current_player as usize].retain(|c| c.id != card_id);
                if !self.no_changes {
                    new_game.changes[0].push(Change {
                        change_type: ChangeType::Play,
                        object_id: card_id,
                        source_offset: new_game.current_player,
                        dest: Location::Play,
                        dest_offset: new_game.current_player,
                        player: new_game.current_player,
                        ..Default::default()
                    });
                    new_game.changes[0].append(
                        reorder_hand(
                            new_game.current_player,
                            &new_game.hands[new_game.current_player as usize],
                        )
                        .as_mut(),
                    );
                }
                let last_change = new_game.changes.len() - 1;
                let mut changes = hide_playable(&new_game);
                new_game.changes[last_change].append(&mut changes);
                new_game.current_trick[new_game.current_player as usize] = Some(*card);

                if new_game.lead_suit.is_none() {
                    new_game.lead_suit = Some(card.suit);
                } else if Some(card.suit) != new_game.lead_suit {
                    // Player has revealed a void in the led suit
                    new_game.voids[new_game.current_player as usize]
                        .insert(new_game.lead_suit.unwrap());
                }
                new_game.current_player = (new_game.current_player + 1) % 3;
                // end trick
                if new_game.current_trick.iter().flatten().count() == 3 {
                    let trick_winner = get_winner(
                        new_game.lead_suit,
                        new_game.trump_suit,
                        &new_game.current_trick,
                    );
                    let winning_card = new_game.current_trick[trick_winner as usize]
                        .expect("there has to be a trick_winner card");
                    new_game.tricks_taken[trick_winner as usize] += 1;
                    new_game.trick_count += 1;
                    new_game.last_trick = Some((new_game.current_trick, trick_winner as usize));
                    // winner of the trick leads
                    new_game.current_player = trick_winner;
                    new_game.lead_player = trick_winner;
                    if !self.no_changes {
                        new_game.changes.push(vec![
                            Change {
                                change_type: ChangeType::ShowWinningCard,
                                object_id: winning_card.id,
                                dest: Location::Play,
                                ..Default::default()
                            },
                            Change {
                                change_type: ChangeType::OptionalPause,
                                object_id: 0,
                                dest: Location::Play,
                                ..Default::default()
                            },
                            Change {
                                object_id: winning_card.id,
                                change_type: ChangeType::HidePlayable,
                                dest: Location::Hand,
                                dest_offset: new_game.current_player,
                                ..Default::default()
                            },
                        ]);
                    }
                    new_game.changes.push(vec![]); // trick back to player
                    let offset: usize = new_game.changes.len() - 1;
                    for player in 0..3 {
                        let card = new_game.current_trick[player]
                            .expect("each player should have played a card");
                        new_game.changes[offset].push(Change {
                            change_type: ChangeType::TricksToWinner,
                            object_id: card.id,
                            source_offset: player as i32,
                            dest: Location::TricksTaken,
                            player: trick_winner,
                            tricks_taken: new_game.tricks_taken[trick_winner as usize],
                            ..Default::default()
                        });
                    }

                    if new_game.hands.iter().all(|h| h.is_empty()) {
                        // hand end
                        let reveal_bid_offset: usize = new_game.changes.len() - 1;
                        for player in 0..3 {
                            let score = new_game.bids[player]
                                .expect("Must have bid here")
                                .score_for_tricks(
                                    new_game.bid_cards[player],
                                    new_game.tricks_taken[player],
                                );
                            new_game.scores[player] += score;
                            new_game.scores_this_hand[player] += score;
                        }
                        if !new_game.no_changes {
                            for player in 0..3 {
                                // reveal player's bid display (e.g. 2 or ? -> 2 or 3)
                                // only affects players that bid easy bids
                                new_game.changes[reveal_bid_offset].push(Change {
                                    change_type: ChangeType::BidDisplay,
                                    object_id: -1,
                                    source_offset: player as i32,
                                    dest: Location::BidDisplay,
                                    player: player as i32,
                                    bid_display: new_game.bids[player]
                                        .unwrap()
                                        .bid_display(new_game.bid_cards[player], true),
                                    ..Default::default()
                                });
                                // reveal bid cards (will only affect players that had a hidden easy bid card)
                                new_game.changes[reveal_bid_offset].push(Change {
                                    change_type: ChangeType::Bid,
                                    object_id: new_game.bid_cards[player][1].unwrap().id,
                                    source_offset: player as i32,
                                    dest: Location::Bid,
                                    dest_offset: 1,
                                    player: player as i32,
                                    faceup: Some(true),
                                    ..Default::default()
                                });
                                // modify player's score
                                new_game.changes.push(vec![Change {
                                    change_type: ChangeType::Score,
                                    object_id: player as i32,
                                    player: player as i32,
                                    dest: Location::Score,
                                    start_score: self.scores[player],
                                    end_score: new_game.scores[player],
                                    ..Default::default()
                                }]);
                            }
                            // let the human user see the result of the round
                            new_game.changes.push(vec![Change {
                                change_type: ChangeType::OptionalPause,
                                object_id: 0,
                                dest: Location::Play,
                                ..Default::default()
                            }]);
                        }
                        if new_game.round >= 6 {
                            // game end
                            // find winners - if human player is a winner set them as the exclusive winner
                            let max_score: i32 = *new_game.scores.iter().max().unwrap();
                            for player in 0..3 {
                                if new_game.scores[player] == max_score {
                                    new_game.winner = Some(player as i32);
                                    if new_game.human_player[player] {
                                        // if the human player is among the winners - set them as the winner
                                        break;
                                    }
                                }
                            }
                            if !self.no_changes {
                                new_game.changes.push(vec![Change {
                                    change_type: ChangeType::GameOver,
                                    dest: Location::Deck,
                                    ..Default::default()
                                }]);
                            }
                            return new_game;
                        }
                        new_game.changes.push(vec![Change {
                            change_type: ChangeType::Shuffle,
                            object_id: 0,
                            source_offset: 0,
                            dest: Location::Deck,
                            dest_offset: 0,
                            round: new_game.round + 1,
                            ..Default::default()
                        }]);
                        return new_game.deal();
                    }

                    new_game.current_player = new_game.lead_player;
                    new_game.state = State::Play;

                    new_game.current_trick = [None, None, None];
                    new_game.lead_suit = None;
                }
                let change_offset = &new_game.changes.len() - 1;
                if !self.no_changes {
                    let mut new_changes = show_playable(&new_game);
                    new_game.changes[change_offset].append(&mut new_changes);
                }
                new_game
            }
        }
    }

    pub fn get_moves(self: &Game) -> Vec<i32> {
        match self.state {
            State::TrumpSelect => {
                vec![TRUMP, NO_TRUMP]
            }
            State::BidType => {
                if self.bid_cards[self.current_player as usize][0]
                    .unwrap()
                    .value
                    == self.bid_cards[self.current_player as usize][1]
                        .unwrap()
                        .value
                {
                    // difference bids with the same value (e.g. 4 - 4 = 0) is not allowed
                    // zero bids are always categorized as zero bids and are worth 6 points when made
                    vec![BID_TYPE_EASY, BID_TYPE_TOP, BID_TYPE_ZERO]
                } else {
                    vec![
                        BID_TYPE_EASY,
                        BID_TYPE_TOP,
                        BID_TYPE_DIFFERENCE,
                        BID_TYPE_ZERO,
                    ]
                }
            }
            State::BidCard => self.hands[self.current_player as usize]
                .iter()
                .map(|c| move_offset(self.state, c))
                .collect(),
            State::DealerSelect => {
                vec![DEALER_SELECT_CARD, DEALER_SELECT_CARD + 1]
            }
            _ => {
                let actions: Vec<i32>;
                if self.lead_suit.is_some() {
                    actions = self.hands[self.current_player as usize]
                        .iter()
                        .filter(|c| Some(c.suit) == self.lead_suit)
                        .map(|c| move_offset(self.state, c))
                        .collect();
                    if !actions.is_empty() {
                        return actions;
                    }
                }
                self.hands[self.current_player as usize]
                    .iter()
                    .map(|c| move_offset(self.state, c))
                    .collect()
            }
        }
    }
}

fn bid_options(bid_cards: [Option<Card>; 2], moves: Vec<i32>) -> Vec<BidOption> {
    let mut bid_options: Vec<BidOption> = moves
        .into_iter()
        .map(|bid_option| BidOption {
            id: bid_option,
            description: offset_to_bid_type(bid_option).bid_display_detailed(bid_cards),
        })
        .collect();

    bid_options.push(BidOption {
        id: -1,
        description: "Undo".to_string(),
    });

    bid_options
}

fn card_sorter(a: &Card, b: &Card) -> Ordering {
    match a.suit.cmp(&b.suit) {
        Ordering::Less => Ordering::Less,
        Ordering::Greater => Ordering::Greater,
        Ordering::Equal => a.value.cmp(&b.value),
    }
}

pub fn get_winner(
    lead_suit: Option<Suit>,
    trump_suit: Option<Suit>,
    trick: &[Option<Card>; 3],
) -> i32 {
    let mut card_id_to_player: HashMap<i32, i32> = HashMap::new();
    for (player, card) in trick.iter().enumerate() {
        if let Some(card) = card {
            card_id_to_player.insert(card.id, player as i32);
        }
    }
    let mut cards: Vec<Card> = trick
        .iter() // Convert the Vec into an Iterator
        .filter_map(|&x| x) // filter_map will only pass through the Some values
        .collect();
    cards.sort_by_key(|c| std::cmp::Reverse(value_for_card(lead_suit, trump_suit, c)));
    *card_id_to_player
        .get(&cards.first().expect("there should be a winning card").id)
        .expect("cards_to_player missing card")
}

pub fn value_for_card(lead_suit: Option<Suit>, trump_suit: Option<Suit>, card: &Card) -> i32 {
    let mut bonus: i32 = 0;
    if Some(card.suit) == lead_suit {
        bonus += 100;
    }
    if trump_suit == Some(card.suit) {
        bonus += 200;
    }
    card.value + bonus
}

pub fn reorder_hand(player: i32, hand: &[Card]) -> Vec<Change> {
    let mut changes: Vec<Change> = vec![];
    for (offset_in_hand, card) in hand.iter().enumerate() {
        changes.push(Change {
            object_id: card.id,
            player,
            dest: Location::Hand,
            change_type: ChangeType::Reorder,
            hand_offset: offset_in_hand as i32,
            length: hand.len() as i32,
            ..Default::default()
        });
    }
    changes
}

fn show_playable(new_game: &Game) -> Vec<Change> {
    if new_game.no_changes {
        return vec![];
    }
    let mut changes: Vec<Change> = vec![];

    if new_game.current_player == 0 {
        if new_game.state == State::BidCard && new_game.bid_cards[0][0].is_none() {
            changes.push(Change {
                message: Some("Select your primary bid card".to_string()),
                change_type: ChangeType::Message,
                object_id: -1,
                dest: Location::Message,
                ..Default::default()
            });
        }
        if new_game.state == State::DealerSelect {
            let message = if new_game.dealer_select[0].suit != new_game.dealer_select[1].suit {
                "\nand name trump as its suit"
            } else {
                "\nand optionally name trump\nas its suit"
            };
            changes.push(Change {
                change_type: ChangeType::Message,
                message: Some(format!("Select a card to take{}", message)),
                object_id: -1,
                dest: Location::Message,
                ..Default::default()
            });
            for card in new_game.dealer_select.clone().into_iter() {
                changes.push(Change {
                    object_id: card.id,
                    change_type: ChangeType::ShowPlayable,
                    dest: Location::Hand,
                    dest_offset: new_game.current_player,
                    ..Default::default()
                });
            }
        } else {
            for action in new_game.get_moves() {
                changes.push(Change {
                    object_id: card_offset(new_game.state, action),
                    change_type: ChangeType::ShowPlayable,
                    dest: Location::Hand,
                    dest_offset: new_game.current_player,
                    ..Default::default()
                });
            }
        }
        changes
    } else {
        let mut hide_changes = hide_playable(new_game);
        changes.append(&mut hide_changes);
        changes
    }
}

fn hide_playable(new_game: &Game) -> Vec<Change> {
    if new_game.no_changes {
        return vec![];
    }
    let mut changes: Vec<Change> = vec![];
    for card in &new_game.hands[0] {
        changes.push(Change {
            object_id: card.id,
            change_type: ChangeType::HidePlayable,
            dest: Location::Hand,
            dest_offset: new_game.current_player,
            ..Default::default()
        });
    }
    changes
}

use duplicate::duplicate_item;
#[duplicate_item(name; [ismcts::Game]; [ismctsbaseline::Game])]
impl name for Game {
    type Move = i32;
    type PlayerTag = i32;
    type MoveList = Vec<i32>;

    fn randomize_determination(&mut self, _observer: Self::PlayerTag) {
        let rng = &mut thread_rng();

        for p1 in 0..3 {
            for p2 in 0..3 {
                if p1 == self.current_player() || p2 == self.current_player() || p1 == p2 {
                    continue;
                }

                // Add hidden bid cards to player's hands so they can be swapped
                for player in [p1 as usize, p2 as usize] {
                    if self.bids[player] == Some(BidType::Easy)
                        && self.bid_cards[player][1].is_some()
                    {
                        let bid_card = self.bid_cards[player][1].unwrap();
                        self.hands[player].push(bid_card);
                    }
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
                    |c: &Card| !combined_voids.contains(&c.suit),
                    &mut new_hands,
                    rng,
                );

                self.hands[p1 as usize] = new_hands[0].clone();
                self.hands[p2 as usize] = new_hands[1].clone();

                for player in [p1 as usize, p2 as usize] {
                    if self.bids[player] == Some(BidType::Easy)
                        && self.bid_cards[player][1].is_some()
                    {
                        // randomly take one of the cards and make it the hidden card
                        self.bid_cards[player][1] = self.hands[player].pop();
                    }
                }
            }
        }
    }

    fn current_player(&self) -> Self::PlayerTag {
        self.current_player
    }

    fn next_player(&self) -> Self::PlayerTag {
        (self.current_player + 1) % 3
    }

    fn available_moves(&self) -> Self::MoveList {
        self.get_moves()
    }

    fn make_move(&mut self, mov: &Self::Move) {
        // FIXME - updating in place would be much faster
        let _ = mem::replace(self, self.clone().clone_and_apply_move(*mov));
    }

    fn result(&self, player: Self::PlayerTag) -> Option<f64> {
        if self.winner.is_none() {
            None
        } else {
            let mut sorted_scores = self.scores_this_hand;
            sorted_scores.sort();
            sorted_scores.reverse();
            let scorer_count = sorted_scores.iter().filter(|&x| *x > 0).count();
            let high_score = sorted_scores[0];
            let mut score = self.scores_this_hand[player as usize];
            if score <= 0 {
                // Capping the score at -8
                score = min(-8, score);
                let normalized_score = (score.abs() as f64) / 8.0;
                // Normalizing the score to 0 - .2
                Some(0.2 * (1.0 - normalized_score))
            } else {
                // divide by number of > 0 scoring players to incentivize
                // minimizing the number of other winners
                let score = (score as f64 / high_score as f64) / scorer_count as f64;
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
    pub state: State,
    pub current_player: usize,
    pub dealer: usize,
    pub round: i32,
    pub scores: [i32; 3],
    pub scores_this_hand: [i32; 3],
    pub winner: Option<usize>,
    // Only this player's hand is visible
    pub hand: Vec<Card>,
    pub hand_sizes: [usize; 3],
    pub bids: [Option<BidType>; 3],
    // The hidden card of an easy bid (or of a bid being made) is only shown to its owner
    pub bid_cards: [[Option<Card>; 2]; 3],
    // The two face-up cards the dealer chooses from
    pub dealer_select: Vec<Card>,
    pub trump_suit: Option<Suit>,
    pub lead_suit: Option<Suit>,
    pub current_trick: [Option<Card>; 3],
    pub last_trick: Option<([Option<Card>; 3], usize)>,
    pub tricks_taken: [i32; 3],
    pub voids: [Vec<Suit>; 3],
    pub trick_count: usize,
    // Empty unless this player can move now
    pub legal_moves: Vec<i32>,
}

impl Game {
    pub fn view_for(&self, player: usize) -> PlayerView {
        let mut hand = self.hands[player].clone();
        hand.sort_by(card_sorter);
        let bid_cards = [0, 1, 2].map(|p| {
            let second_visible =
                p == player || matches!(self.bids[p], Some(bid) if bid != BidType::Easy);
            [
                self.bid_cards[p][0],
                self.bid_cards[p][1].filter(|_| second_visible),
            ]
        });
        PlayerView {
            player,
            state: self.state,
            current_player: self.current_player as usize,
            dealer: self.dealer as usize,
            round: self.round,
            scores: self.scores,
            scores_this_hand: self.scores_this_hand,
            winner: self.winner.map(|w| w as usize),
            hand,
            hand_sizes: [0, 1, 2].map(|p| self.hands[p].len()),
            bids: self.bids,
            bid_cards,
            dealer_select: if self.state == State::DealerSelect {
                self.dealer_select.clone()
            } else {
                vec![]
            },
            trump_suit: self.trump_suit,
            lead_suit: self.lead_suit,
            current_trick: self.current_trick,
            last_trick: self.last_trick,
            tricks_taken: self.tricks_taken,
            voids: [0, 1, 2].map(|p| {
                let mut voids: Vec<Suit> = self.voids[p].iter().copied().collect();
                voids.sort();
                voids
            }),
            trick_count: self.trick_count,
            legal_moves: if self.winner.is_none() && player as i32 == self.current_player {
                self.get_moves()
            } else {
                vec![]
            },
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

impl RoomGame for Game {
    const ID: &'static str = "dealers_dilemma";
    const NAME: &'static str = "Dealer's Dilemma";
    const PLAYER_COUNTS: &'static [usize] = &[3];

    type View = PlayerView;

    fn new_room(_num_players: usize, human_players: Vec<usize>) -> Self {
        let mut human_player = [false; 3];
        for p in human_players {
            human_player[p] = true;
        }
        let mut game = Game {
            dealer: 2,
            current_player: 2,
            human_player,
            no_changes: true,
            ..Default::default()
        }
        .deal();
        game.changes = vec![];
        game
    }

    fn num_players(&self) -> usize {
        3
    }

    fn room_status(&self) -> RoomStatus {
        RoomStatus {
            current_player: self.current_player as usize,
            game_over: self.winner.is_some(),
            current_is_human: self.human_player[self.current_player as usize],
            trick_count: self.trick_count,
        }
    }

    fn player_view(&self, player: usize) -> PlayerView {
        self.view_for(player)
    }

    fn table(&self, player: usize) -> Table {
        let view = self.view_for(player);
        let hand: Vec<TableCard> = view.hand.iter().map(|c| c.table_card()).collect();
        let label = |c: &Card| c.table_card().label;
        let legal_moves = view
            .legal_moves
            .iter()
            .map(|&action| match (self.state, action) {
                (State::DealerSelect, _) => {
                    let i = (action - DEALER_SELECT_CARD) as usize;
                    let take = self.dealer_select[i];
                    let lead = self.dealer_select[1 - i];
                    TableMove::new(
                        action,
                        format!(
                            "Take {} (lead {}, {:?} is trump)",
                            label(&take),
                            label(&lead),
                            take.suit
                        ),
                    )
                }
                (State::TrumpSelect, TRUMP) => TableMove::new(action, "Trump"),
                (State::TrumpSelect, _) => TableMove::new(action, "No trump"),
                (State::BidType, _) => TableMove::new(
                    action,
                    offset_to_bid_type(action)
                        .bid_display_detailed(self.bid_cards[self.current_player as usize]),
                ),
                (State::BidCard, _) => {
                    let mut m = TableMove::card(action - BID_CARD_OFFSET, &hand);
                    m.action = action;
                    m.label = format!("Bid {}", m.label);
                    m
                }
                _ => TableMove::card(action, &hand),
            })
            .collect();
        let bids: Vec<String> = (0..3)
            .map(|p| {
                let bid = match self.bids[p] {
                    Some(bid) => bid.bid_display(self.bid_cards[p], p == player),
                    None => "?".to_string(),
                };
                format!(
                    "player {} bid {}, took {}",
                    p + 1,
                    bid,
                    self.tricks_taken[p]
                )
            })
            .collect();
        let action = match self.state {
            State::DealerSelect => "The dealer takes one of two cards and leads the other",
            State::TrumpSelect => "The dealer chooses trump or no trump",
            State::BidCard => {
                "Bid by putting 2 cards from your hand on the table (the first is shown)"
            }
            State::BidType => "Choose how your bid cards count",
            State::Play => "Play a card",
        };
        let trump = match self.trump_suit {
            Some(suit) => format!("{:?}", suit),
            None if self.state == State::Play => "none".to_string(),
            None => "not chosen yet".to_string(),
        };
        Table {
            current_player: self.current_player as usize,
            game_over: self.winner.is_some(),
            winners: self.winner.map(|w| w as usize).into_iter().collect(),
            prompt: format!(
                "{}. Hand {} of 6, dealer: player {}. Trump: {}. {}",
                action,
                self.round,
                self.dealer + 1,
                trump,
                bids.join("; ")
            ),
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

    // Undo (-1) is not offered: the engine's undo assumes the human is seat 0
    fn try_room_move(&mut self, player: usize, action: i32) -> Result<(), String> {
        if self.winner.is_some() {
            return Err("game is over".to_string());
        }
        if player as i32 != self.current_player {
            return Err(format!("it is not player {}'s turn", player));
        }
        if !self.get_moves().contains(&action) {
            return Err(format!("invalid move: {}", action));
        }
        *self = self.clone().clone_and_apply_move(action);
        self.changes = vec![];
        Ok(())
    }

    fn ai_move(&self, iterations: usize, threads: usize) -> i32 {
        let mut game = self.clone();
        // Evaluate a single hand, as get_mcts_move does
        game.round = 6;
        game.no_changes = true;
        let mut ismcts = IsmctsHandler::new(game);
        ismcts.run_iterations(threads, (iterations / threads).max(1));
        ismcts.best_move().expect("should have a move to make")
    }
}

pub fn get_mcts_move(game: &Game, iterations: i32) -> i32 {
    let mut new_game = game.clone();
    new_game.round = 6;
    new_game.no_changes = true;
    let mut ismcts = IsmctsHandler::new(new_game);
    let parallel_threads: usize = 8;
    ismcts.run_iterations(
        parallel_threads,
        (iterations as f64 / parallel_threads as f64) as usize,
    );
    ismcts.best_move().expect("should have a move to make")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_view_hides_the_hidden_card_of_an_easy_bid() {
        let mut game = <Game as RoomGame>::new_room(3, vec![0, 1, 2]);
        // Play until someone has made an easy bid
        let bidder = loop {
            let player = game.current_player as usize;
            let moves = game.get_moves();
            let action = if game.state == State::BidType {
                BID_TYPE_EASY
            } else {
                moves[0]
            };
            game.try_room_move(player, action).unwrap();
            if game.bids[player] == Some(BidType::Easy) {
                break player;
            }
        };
        let hidden = game.bid_cards[bidder][1].unwrap();
        for viewer in 0..3 {
            let view = game.view_for(viewer);
            let shown = view.bid_cards[bidder][1];
            if viewer == bidder {
                assert_eq!(shown, Some(hidden));
            } else {
                assert_eq!(shown, None);
                assert!(!view.hand.contains(&hidden));
            }
            assert_eq!(view.bid_cards[bidder][0], game.bid_cards[bidder][0]);
        }
    }

    #[test]
    fn test_deck() {
        let d = deck();
        assert_eq!(d.len(), 36);
    }

    #[test]
    fn test_get_winner() {
        assert_eq!(
            get_winner(
                Some(Suit::Blue),
                Some(Suit::Blue),
                &[
                    Some(Card {
                        id: 0,
                        value: 7,
                        suit: Suit::Blue
                    }),
                    Some(Card {
                        id: 1,
                        value: 8,
                        suit: Suit::Blue
                    }),
                    Some(Card {
                        id: 2,
                        value: 9,
                        suit: Suit::Blue
                    }),
                ]
            ),
            2
        );
        assert_eq!(
            get_winner(
                Some(Suit::Blue),
                Some(Suit::Blue),
                &[
                    Some(Card {
                        id: 0,
                        value: 9,
                        suit: Suit::Blue
                    }),
                    Some(Card {
                        id: 1,
                        value: 8,
                        suit: Suit::Blue
                    }),
                    Some(Card {
                        id: 2,
                        value: 1,
                        suit: Suit::Red
                    }),
                ]
            ),
            0
        );
        assert_eq!(
            get_winner(
                Some(Suit::Blue),
                Some(Suit::Red),
                &[
                    Some(Card {
                        id: 0,
                        value: 9,
                        suit: Suit::Blue
                    }),
                    Some(Card {
                        id: 1,
                        value: 8,
                        suit: Suit::Blue
                    }),
                    Some(Card {
                        id: 2,
                        value: 1,
                        suit: Suit::Red
                    }),
                ]
            ),
            2
        );
        assert_eq!(
            get_winner(
                Some(Suit::Blue),
                None,
                &[
                    Some(Card {
                        id: 0,
                        value: 9,
                        suit: Suit::Blue
                    }),
                    Some(Card {
                        id: 1,
                        value: 8,
                        suit: Suit::Blue
                    }),
                    Some(Card {
                        id: 2,
                        value: 1,
                        suit: Suit::Red
                    }),
                ]
            ),
            0
        );
    }

    struct BidTestCase {
        bid_type: BidType,
        bid_cards: [Option<Card>; 2],
        tricks: i32,
        expected_score: i32,
    }

    #[test]
    fn test_bid_calculation() {
        let cases = vec![
            // successful top bid
            BidTestCase {
                bid_type: BidType::Top,
                bid_cards: [
                    Some(Card {
                        suit: Suit::Red,
                        value: 2,
                        id: 0,
                    }),
                    Some(Card {
                        suit: Suit::Red,
                        value: 4,
                        id: 0,
                    }),
                ],
                tricks: 2,
                expected_score: 8,
            },
            // failed top bid
            BidTestCase {
                bid_type: BidType::Top,
                bid_cards: [
                    Some(Card {
                        suit: Suit::Red,
                        value: 3,
                        id: 0,
                    }),
                    Some(Card {
                        suit: Suit::Red,
                        value: 4,
                        id: 0,
                    }),
                ],
                tricks: 2,
                expected_score: -2,
            },
            // successful zero bid
            BidTestCase {
                bid_type: BidType::Zero,
                bid_cards: [None, None],
                tricks: 0,
                expected_score: 6,
            },
            // failed zero bid
            BidTestCase {
                bid_type: BidType::Zero,
                bid_cards: [None, None],
                tricks: 2,
                expected_score: -4,
            },
            // successful easy bid - faceup
            BidTestCase {
                bid_type: BidType::Easy,
                bid_cards: [
                    Some(Card {
                        suit: Suit::Red,
                        value: 3,
                        id: 0,
                    }),
                    Some(Card {
                        suit: Suit::Red,
                        value: 4,
                        id: 0,
                    }),
                ],
                tricks: 3,
                expected_score: 4,
            },
            // successful easy bid - facedown
            BidTestCase {
                bid_type: BidType::Easy,
                bid_cards: [
                    Some(Card {
                        suit: Suit::Red,
                        value: 3,
                        id: 0,
                    }),
                    Some(Card {
                        suit: Suit::Red,
                        value: 4,
                        id: 0,
                    }),
                ],
                tricks: 4,
                expected_score: 2,
            },
            // successful easy bid - same value
            BidTestCase {
                bid_type: BidType::Easy,
                bid_cards: [
                    Some(Card {
                        suit: Suit::Red,
                        value: 2,
                        id: 0,
                    }),
                    Some(Card {
                        suit: Suit::Red,
                        value: 2,
                        id: 0,
                    }),
                ],
                tricks: 2,
                expected_score: 4,
            },
            // failed easy bid
            BidTestCase {
                bid_type: BidType::Easy,
                bid_cards: [
                    Some(Card {
                        suit: Suit::Red,
                        value: 3,
                        id: 0,
                    }),
                    Some(Card {
                        suit: Suit::Red,
                        value: 4,
                        id: 0,
                    }),
                ],
                tricks: 5,
                expected_score: -2,
            },
            // successful difference bid
            BidTestCase {
                bid_type: BidType::Difference,
                bid_cards: [
                    Some(Card {
                        suit: Suit::Red,
                        value: 3,
                        id: 0,
                    }),
                    Some(Card {
                        suit: Suit::Red,
                        value: 4,
                        id: 0,
                    }),
                ],
                tricks: 1,
                expected_score: 8,
            },
            // failed difference bid
            BidTestCase {
                bid_type: BidType::Difference,
                bid_cards: [
                    Some(Card {
                        suit: Suit::Red,
                        value: 3,
                        id: 0,
                    }),
                    Some(Card {
                        suit: Suit::Red,
                        value: 4,
                        id: 0,
                    }),
                ],
                tricks: 2,
                expected_score: -2,
            },
        ];
        for test_case in cases.iter() {
            assert_eq!(
                test_case
                    .bid_type
                    .score_for_tricks(test_case.bid_cards, test_case.tricks),
                test_case.expected_score
            );
        }
    }

    #[test]
    fn test_clone_and_apply_move() {
        let mut game = Game::new();
        assert_eq!(game.state, State::DealerSelect);
        game.dealer_select = vec![
            Card {
                id: 5,
                value: 8,
                suit: Suit::Red,
            },
            Card {
                id: 11,
                value: 5,
                suit: Suit::Red,
            },
        ];

        let new_game = game.clone().clone_and_apply_move(DEALER_SELECT_CARD);
        assert_eq!(new_game.trump_suit, None);
        assert_eq!(new_game.state, State::TrumpSelect);

        let new_game = new_game.clone().clone_and_apply_move(TRUMP);
        assert_eq!(new_game.trump_suit, Some(Suit::Red));
        assert_eq!(new_game.state, State::BidCard);

        let new_game = game.clone().clone_and_apply_move(DEALER_SELECT_CARD + 1);
        assert_eq!(new_game.trump_suit, None);
        assert_eq!(new_game.state, State::TrumpSelect);

        let new_game = new_game.clone().clone_and_apply_move(NO_TRUMP);
        assert_eq!(new_game.trump_suit, None);
        assert_eq!(new_game.state, State::BidCard);

        game.dealer_select = vec![
            Card {
                id: 5,
                value: 8,
                suit: Suit::Red,
            },
            Card {
                id: 11,
                value: 5,
                suit: Suit::Red,
            },
        ];
    }

    #[test]
    fn test_random_playthrough() {
        let mut game = Game::new();
        game.round = 6;
        while game.winner.is_none() {
            if game.state == State::Play {
                // all players should have same number of cards
                let mut cards: [usize; 3] = [0, 0, 0];
                for player in 0..3 {
                    cards[player] += game.hands[player].len();
                    if game.current_trick[player].is_some() {
                        cards[player] += 1;
                    }
                }
                assert_eq!(cards[0], cards[1]);
                assert_eq!(cards[1], cards[2]);
            }
            let mut moves = game.get_moves();
            moves.shuffle(&mut thread_rng());
            let action = *moves.first().unwrap();
            game = game.clone_and_apply_move(action);
        }
    }

    #[test]
    fn test_mcts_playthrough() {
        let mut iterations = [10, 250, 1000];
        let mut wins: HashMap<i32, i32> = HashMap::from_iter(iterations.iter().map(|i| (*i, 0)));
        let mut scores: HashMap<i32, i32> = HashMap::from_iter(iterations.iter().map(|i| (*i, 0)));
        // 0..100 for comparisons
        for i in 0..1 {
            iterations.shuffle(&mut thread_rng());
            let mut game = Game::new();
            game.dealer = i % 3;
            game.current_player = i % 3;
            game = game.deal();
            game.round = 6;
            while game.winner.is_none() {
                let action = get_mcts_move(&game, iterations[game.current_player as usize]);
                game = game.clone_and_apply_move(action);
            }
            let max_score: i32 = *game.scores.iter().max().unwrap();
            for player in 0..3 {
                if game.scores[player] == max_score {
                    let wins = wins.get_mut(&iterations[player]).unwrap();
                    *wins += 1;
                }
                let scores = scores.get_mut(&iterations[player]).unwrap();
                *scores += game.scores[player];
            }
        }
        println!("wins: {:?} scores: {:?}", wins, scores);
    }

    #[test]
    fn test_void_tracks_lead_suit_not_played_suit() {
        // When a player can't follow the led suit, the LEAD suit should be
        // recorded as a void — not the suit they actually played.
        let mut game = Game::default();
        game.no_changes = true;
        game.state = State::Play;
        game.current_player = 0;
        game.lead_player = 0;
        game.trump_suit = Some(Suit::Red);

        // Player 0 has Blue cards, Player 1 has only Green (no Blue)
        game.hands = [
            vec![Card {
                id: 0,
                value: 7,
                suit: Suit::Blue,
            }],
            vec![Card {
                id: 1,
                value: 8,
                suit: Suit::Green,
            }],
            vec![Card {
                id: 2,
                value: 9,
                suit: Suit::Blue,
            }],
        ];

        // Player 0 leads Blue
        game = game.clone_and_apply_move(0); // plays Blue 7

        // Player 1 plays Green (can't follow Blue)
        assert!(game.voids[1].is_empty(), "No voids recorded yet");
        game = game.clone_and_apply_move(1); // plays Green 8

        // Player 1 should be void in Blue (the led suit), NOT Green (what they played)
        assert!(
            game.voids[1].contains(&Suit::Blue),
            "Player 1 should be void in Blue (the led suit), got: {:?}",
            game.voids[1]
        );
        assert!(
            !game.voids[1].contains(&Suit::Green),
            "Player 1 should NOT be void in Green (the suit they played)"
        );
    }
}
