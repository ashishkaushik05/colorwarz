use serde::{Deserialize, Serialize};
use thiserror::Error;

pub const BOARD_SIZE: usize = 5;
pub const THRESHOLD: u16 = 4;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Player {
    Red,
    Blue,
}

impl Player {
    pub fn other(self) -> Self {
        match self {
            Self::Red => Self::Blue,
            Self::Blue => Self::Red,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct Cell {
    pub count: u16,
    pub owner: Option<Player>,
}

impl Cell {
    pub const fn empty() -> Self {
        Self {
            count: 0,
            owner: None,
        }
    }

    pub const fn owned(count: u16, owner: Player) -> Self {
        Self {
            count,
            owner: Some(owner),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct BoardState {
    pub cells: [[Cell; BOARD_SIZE]; BOARD_SIZE],
    pub current_player: Player,
    pub move_count: u32,
    pub turn_counts: TurnCounts,
    pub finished: bool,
    pub winner: Option<Player>,
}

impl Default for BoardState {
    fn default() -> Self {
        Self::new()
    }
}

impl BoardState {
    pub fn new() -> Self {
        let mut cells = [[Cell::empty(); BOARD_SIZE]; BOARD_SIZE];
        cells[1][1] = Cell::owned(3, Player::Red);
        cells[3][3] = Cell::owned(3, Player::Blue);

        Self {
            cells,
            current_player: Player::Red,
            move_count: 0,
            turn_counts: TurnCounts::default(),
            finished: false,
            winner: None,
        }
    }

    pub fn totals(&self) -> PlayerTotals {
        let mut totals = PlayerTotals::default();

        for row in &self.cells {
            for cell in row {
                match cell.owner {
                    Some(Player::Red) => totals.red += cell.count,
                    Some(Player::Blue) => totals.blue += cell.count,
                    None => {}
                }
            }
        }

        totals
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct TurnCounts {
    pub red: u32,
    pub blue: u32,
}

impl TurnCounts {
    fn increment(&mut self, player: Player) {
        match player {
            Player::Red => self.red += 1,
            Player::Blue => self.blue += 1,
        }
    }

    fn both_players_moved(self) -> bool {
        self.red > 0 && self.blue > 0
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct PlayerTotals {
    pub red: u16,
    pub blue: u16,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct GameMove {
    pub row: usize,
    pub col: usize,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct CellDelta {
    pub row: usize,
    pub col: usize,
    pub cell: Cell,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct MoveOutcome {
    pub board: BoardState,
    pub changed_cells: Vec<CellDelta>,
    pub burst_cells: Vec<[usize; 2]>,
    pub bursts: u32,
    pub leaks: u32,
    pub totals: PlayerTotals,
}

#[derive(Clone, Debug, Error, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "code", content = "detail")]
pub enum MoveError {
    #[error("game is already finished")]
    GameFinished,
    #[error("cell is outside the board")]
    OutOfBounds,
    #[error("you can only place into a cell you own")]
    NotOwned,
}

pub fn apply_move(board: &BoardState, game_move: GameMove) -> Result<MoveOutcome, MoveError> {
    if board.finished {
        return Err(MoveError::GameFinished);
    }

    if !in_bounds(game_move.row, game_move.col) {
        return Err(MoveError::OutOfBounds);
    }

    let player = board.current_player;
    if board.cells[game_move.row][game_move.col].owner != Some(player) {
        return Err(MoveError::NotOwned);
    }

    let mut next = board.clone();
    let mut changed = [[false; BOARD_SIZE]; BOARD_SIZE];
    let mut queue = Vec::<(usize, usize)>::new();
    let mut queued = [[false; BOARD_SIZE]; BOARD_SIZE];
    let mut burst_cells = Vec::new();
    let mut bursts = 0;
    let mut leaks = 0;

    add_ball(&mut next, game_move.row, game_move.col, player);
    changed[game_move.row][game_move.col] = true;
    enqueue_if_ready(&next, &mut queue, &mut queued, game_move.row, game_move.col);

    while let Some((row, col)) = queue.pop() {
        queued[row][col] = false;

        if next.cells[row][col].count < THRESHOLD {
            continue;
        }

        next.cells[row][col].count -= THRESHOLD;
        next.cells[row][col].owner = if next.cells[row][col].count == 0 {
            None
        } else {
            Some(player)
        };
        changed[row][col] = true;
        bursts += 1;
        burst_cells.push([row, col]);

        for (next_row, next_col) in neighbors(row, col) {
            match (next_row, next_col) {
                (Some(r), Some(c)) => {
                    add_ball(&mut next, r, c, player);
                    changed[r][c] = true;
                    enqueue_if_ready(&next, &mut queue, &mut queued, r, c);
                }
                _ => leaks += 1,
            }
        }
    }

    normalize_empty_cells(&mut next);

    next.move_count += 1;
    next.turn_counts.increment(player);

    let totals = next.totals();
    if next.turn_counts.both_players_moved() && totals.red == 0 {
        next.finished = true;
        next.winner = Some(Player::Blue);
    } else if next.turn_counts.both_players_moved() && totals.blue == 0 {
        next.finished = true;
        next.winner = Some(Player::Red);
    } else {
        next.current_player = player.other();
    }

    let changed_cells = changed
        .iter()
        .enumerate()
        .flat_map(|(row, cols)| {
            cols.iter()
                .enumerate()
                .filter_map(move |(col, is_changed)| {
                    is_changed.then_some(CellDelta {
                        row,
                        col,
                        cell: next.cells[row][col],
                    })
                })
        })
        .collect();

    Ok(MoveOutcome {
        board: next,
        changed_cells,
        burst_cells,
        bursts,
        leaks,
        totals,
    })
}

fn add_ball(board: &mut BoardState, row: usize, col: usize, player: Player) {
    board.cells[row][col].count += 1;
    board.cells[row][col].owner = Some(player);
}

fn enqueue_if_ready(
    board: &BoardState,
    queue: &mut Vec<(usize, usize)>,
    queued: &mut [[bool; BOARD_SIZE]; BOARD_SIZE],
    row: usize,
    col: usize,
) {
    if board.cells[row][col].count >= THRESHOLD && !queued[row][col] {
        queue.push((row, col));
        queued[row][col] = true;
    }
}

fn normalize_empty_cells(board: &mut BoardState) {
    for row in &mut board.cells {
        for cell in row {
            if cell.count == 0 {
                cell.owner = None;
            }
        }
    }
}

fn in_bounds(row: usize, col: usize) -> bool {
    row < BOARD_SIZE && col < BOARD_SIZE
}

fn neighbors(row: usize, col: usize) -> [(Option<usize>, Option<usize>); 4] {
    [
        (row.checked_sub(1), Some(col)),
        ((row + 1 < BOARD_SIZE).then_some(row + 1), Some(col)),
        (Some(row), col.checked_sub(1)),
        (Some(row), (col + 1 < BOARD_SIZE).then_some(col + 1)),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_with_locked_initial_position() {
        let board = BoardState::new();

        assert_eq!(board.current_player, Player::Red);
        assert_eq!(board.cells[1][1], Cell::owned(3, Player::Red));
        assert_eq!(board.cells[3][3], Cell::owned(3, Player::Blue));
        assert_eq!(board.totals(), PlayerTotals { red: 3, blue: 3 });
    }

    #[test]
    fn rejects_empty_and_enemy_cells() {
        let board = BoardState::new();

        assert_eq!(
            apply_move(&board, GameMove { row: 0, col: 0 }).unwrap_err(),
            MoveError::NotOwned
        );
        assert_eq!(
            apply_move(&board, GameMove { row: 3, col: 3 }).unwrap_err(),
            MoveError::NotOwned
        );
    }

    #[test]
    fn opening_move_bursts_to_four_neighbors_without_winner() {
        let board = BoardState::new();
        let outcome = apply_move(&board, GameMove { row: 1, col: 1 }).unwrap();

        assert_eq!(outcome.bursts, 1);
        assert_eq!(outcome.leaks, 0);
        assert_eq!(outcome.board.cells[1][1], Cell::empty());
        assert_eq!(outcome.board.cells[0][1], Cell::owned(1, Player::Red));
        assert_eq!(outcome.board.cells[2][1], Cell::owned(1, Player::Red));
        assert_eq!(outcome.board.cells[1][0], Cell::owned(1, Player::Red));
        assert_eq!(outcome.board.cells[1][2], Cell::owned(1, Player::Red));
        assert_eq!(outcome.board.current_player, Player::Blue);
        assert!(!outcome.board.finished);
    }

    #[test]
    fn corner_burst_leaks_two_balls() {
        let mut board = BoardState::new();
        board.cells = [[Cell::empty(); BOARD_SIZE]; BOARD_SIZE];
        board.cells[0][0] = Cell::owned(3, Player::Red);
        board.cells[4][4] = Cell::owned(1, Player::Blue);
        board.turn_counts = TurnCounts { red: 1, blue: 1 };

        let outcome = apply_move(&board, GameMove { row: 0, col: 0 }).unwrap();

        assert_eq!(outcome.bursts, 1);
        assert_eq!(outcome.leaks, 2);
        assert_eq!(outcome.board.cells[0][0], Cell::empty());
        assert_eq!(outcome.board.cells[1][0], Cell::owned(1, Player::Red));
        assert_eq!(outcome.board.cells[0][1], Cell::owned(1, Player::Red));
    }

    #[test]
    fn capture_can_cascade_through_enemy_cell() {
        let mut board = BoardState::new();
        board.cells = [[Cell::empty(); BOARD_SIZE]; BOARD_SIZE];
        board.cells[2][2] = Cell::owned(3, Player::Red);
        board.cells[2][3] = Cell::owned(3, Player::Blue);
        board.cells[4][4] = Cell::owned(1, Player::Blue);
        board.turn_counts = TurnCounts { red: 1, blue: 1 };

        let outcome = apply_move(&board, GameMove { row: 2, col: 2 }).unwrap();

        assert_eq!(outcome.bursts, 2);
        assert_eq!(outcome.board.cells[2][3], Cell::empty());
        assert_eq!(outcome.board.cells[2][4], Cell::owned(1, Player::Red));
        assert_eq!(outcome.board.totals(), PlayerTotals { red: 7, blue: 1 });
    }
}
