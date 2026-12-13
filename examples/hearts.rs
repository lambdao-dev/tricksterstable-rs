// Average points per hand for an ISMCTS player in seat 0 against random players
use rand::{seq::SliceRandom, thread_rng};
use tricksterstable_rs::games::hearts::{get_mcts_move, HeartsGame};

fn main() {
    let hands = 40;
    for num_players in [3, 4] {
        let mut totals = vec![0; num_players];
        let rng = &mut thread_rng();
        for _ in 0..hands {
            let mut game = HeartsGame::new(num_players);
            game.single_hand = true;
            while game.winner.is_none() {
                let action = if game.current_player == 0 {
                    get_mcts_move(&game, 1000, 4)
                } else {
                    *game.get_moves().choose(rng).unwrap()
                };
                game.apply_move(action);
            }
            for (total, points) in totals.iter_mut().zip(game.last_hand_points.unwrap()) {
                *total += points;
            }
        }
        let averages: Vec<f64> = totals.iter().map(|t| *t as f64 / hands as f64).collect();
        println!(
            "{} players, average points per hand (seat 0 is ISMCTS): {:.1?}",
            num_players, averages
        );
    }
}
