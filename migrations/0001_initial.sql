CREATE EXTENSION IF NOT EXISTS pgcrypto;

CREATE TYPE game_status AS ENUM ('waiting', 'active', 'finished');
CREATE TYPE player_colour AS ENUM ('red', 'blue');

CREATE TABLE users (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    username TEXT NOT NULL UNIQUE,
    email TEXT NOT NULL UNIQUE,
    password_hash TEXT NOT NULL,
    elo INTEGER NOT NULL DEFAULT 1200,
    games_played INTEGER NOT NULL DEFAULT 0,
    wins INTEGER NOT NULL DEFAULT 0,
    losses INTEGER NOT NULL DEFAULT 0,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    avatar_url TEXT
);

CREATE TABLE games (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    player_red_id UUID REFERENCES users(id),
    player_blue_id UUID REFERENCES users(id),
    status game_status NOT NULL DEFAULT 'waiting',
    winner_id UUID REFERENCES users(id),
    started_at TIMESTAMPTZ,
    finished_at TIMESTAMPTZ,
    initial_seed BIGINT NOT NULL DEFAULT 0,
    current_board JSONB NOT NULL,
    move_count INTEGER NOT NULL DEFAULT 0,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE moves (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    game_id UUID NOT NULL REFERENCES games(id) ON DELETE CASCADE,
    player_id UUID REFERENCES users(id),
    turn_number INTEGER NOT NULL,
    row_index INTEGER NOT NULL CHECK (row_index BETWEEN 0 AND 4),
    col_index INTEGER NOT NULL CHECK (col_index BETWEEN 0 AND 4),
    board_state_after JSONB NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (game_id, turn_number)
);

CREATE TABLE elo_history (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    game_id UUID NOT NULL REFERENCES games(id) ON DELETE CASCADE,
    elo_before INTEGER NOT NULL,
    elo_after INTEGER NOT NULL,
    delta INTEGER NOT NULL,
    recorded_at TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE leaderboard_snapshots (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    scope TEXT NOT NULL CHECK (scope IN ('daily', 'weekly', 'all_time')),
    user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    rank INTEGER NOT NULL,
    elo INTEGER NOT NULL,
    wins INTEGER NOT NULL,
    losses INTEGER NOT NULL,
    win_streak INTEGER NOT NULL DEFAULT 0,
    captured_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (scope, captured_at, user_id)
);

CREATE INDEX games_status_idx ON games(status);
CREATE INDEX moves_game_turn_idx ON moves(game_id, turn_number);
CREATE INDEX elo_history_user_recorded_idx ON elo_history(user_id, recorded_at DESC);
CREATE INDEX leaderboard_snapshots_scope_rank_idx ON leaderboard_snapshots(scope, captured_at DESC, rank);
