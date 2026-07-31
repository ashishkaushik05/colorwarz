# Colorwarz Backend

Rust/Axum backend scaffold for the locked Chain Reaction ruleset.

## Run

```sh
cargo run
```

Default URL: `http://127.0.0.1:3000`

## Implemented

- Pure Rust 5x5 leaky-4 engine in `src/engine.rs`
- Axum HTTP server in `src/main.rs`
- In-memory game sessions for the first playable backend slice
- REST endpoints:
  - `GET /health`
  - `GET /api/rules`
  - `POST /api/games`
  - `GET /api/games/{game_id}`
  - `POST /api/games/{game_id}/moves`
- WebSocket endpoint:
  - `GET /ws/games/{game_id}`
- PostgreSQL schema template in `migrations/0001_initial.sql`
- Deployment/config templates: `.env.example`, `Dockerfile`

## REST example

```sh
curl -s -X POST http://127.0.0.1:3000/api/games \
  -H 'content-type: application/json' \
  -d '{}'
```

```sh
curl -s -X POST http://127.0.0.1:3000/api/games/$GAME_ID/moves \
  -H 'content-type: application/json' \
  -d '{"row":1,"col":1}'
```

## WebSocket envelope

Client messages:

```json
{"type":"join_game","payload":{"player_id":"local-red"}}
{"type":"place_ball","payload":{"row":1,"col":1}}
{"type":"resign","payload":{"player":"red"}}
{"type":"ping"}
```

Server messages:

```json
{"type":"game_state","payload":{"game_id":"...","state":{}}}
{"type":"move_accepted","payload":{"game_id":"...","outcome":{}}}
{"type":"move_rejected","payload":{"reason":"..."}}
{"type":"game_over","payload":{"game_id":"...","winner":"red","state":{}}}
{"type":"opponent_disconnected","payload":{"game_id":"..."}}
{"type":"pong"}
```
