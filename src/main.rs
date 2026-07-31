mod engine;

use std::{collections::HashMap, env, net::SocketAddr, sync::Arc};

use axum::{
    Json, Router,
    extract::{
        Path, State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::StatusCode,
    response::{Html, IntoResponse, Response},
    routing::{get, post},
};
use engine::{BoardState, GameMove, MoveError, MoveOutcome, Player};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use tokio::sync::{RwLock, broadcast};
use tower_http::{cors::CorsLayer, trace::TraceLayer};
use tracing::{error, info, warn};
use uuid::Uuid;

const INDEX_HTML: &str = include_str!("../Chain Reaction.dc.html");

type Games = Arc<RwLock<HashMap<Uuid, GameSession>>>;

#[derive(Clone)]
struct AppState {
    games: Games,
}

#[derive(Clone)]
struct GameSession {
    board: BoardState,
    red_player_id: Option<String>,
    blue_player_id: Option<String>,
    events: broadcast::Sender<ServerMessage>,
}

#[derive(Debug, Deserialize)]
struct CreateGameRequest {
    red_player_id: Option<String>,
    blue_player_id: Option<String>,
}

#[derive(Debug, Serialize)]
struct CreateGameResponse {
    game_id: Uuid,
    state: BoardState,
}

#[derive(Debug, Serialize)]
struct GameSnapshot {
    game_id: Uuid,
    red_player_id: Option<String>,
    blue_player_id: Option<String>,
    state: BoardState,
}

#[derive(Debug, Serialize)]
struct HealthResponse {
    ok: bool,
    service: &'static str,
}

#[derive(Debug, Serialize)]
struct RulesResponse {
    board_size: usize,
    threshold: u16,
    red_starts_at: [usize; 2],
    blue_starts_at: [usize; 2],
    red_first: bool,
    placement: &'static str,
    border_leak: bool,
    win_guard: &'static str,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", content = "payload", rename_all = "snake_case")]
enum ClientMessage {
    JoinGame { player_id: Option<String> },
    PlaceBall { row: usize, col: usize },
    Resign { player: Player },
    Ping,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "type", content = "payload", rename_all = "snake_case")]
enum ServerMessage {
    GameState {
        game_id: Uuid,
        state: BoardState,
    },
    MoveAccepted {
        game_id: Uuid,
        outcome: MoveOutcome,
    },
    MoveRejected {
        reason: String,
    },
    GameOver {
        game_id: Uuid,
        winner: Player,
        state: BoardState,
    },
    OpponentDisconnected {
        game_id: Uuid,
    },
    Pong,
}

#[derive(Debug, Serialize)]
struct ErrorResponse {
    error: String,
}

#[derive(Debug, thiserror::Error)]
enum ApiError {
    #[error("game not found")]
    GameNotFound,
    #[error("{0}")]
    Move(#[from] MoveError),
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = match self {
            Self::GameNotFound => StatusCode::NOT_FOUND,
            Self::Move(_) => StatusCode::BAD_REQUEST,
        };

        (
            status,
            Json(ErrorResponse {
                error: self.to_string(),
            }),
        )
            .into_response()
    }
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "colorwarz_backend=debug,tower_http=debug,axum=info".into()),
        )
        .init();

    let state = AppState {
        games: Arc::new(RwLock::new(HashMap::new())),
    };

    let app = app(state);
    let addr = server_addr();
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .expect("bind server address");

    info!(%addr, "starting colorwarz backend");

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .expect("server failed");
}

fn app(state: AppState) -> Router {
    Router::new()
        .route("/", get(index))
        .route("/health", get(health))
        .route("/api/rules", get(rules))
        .route("/api/games", post(create_game))
        .route("/api/games/{game_id}", get(get_game))
        .route("/api/games/{game_id}/moves", post(post_move))
        .route("/ws/games/{game_id}", get(websocket))
        .layer(CorsLayer::permissive())
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

async fn index() -> Html<&'static str> {
    Html(INDEX_HTML)
}

async fn health() -> Json<HealthResponse> {
    Json(HealthResponse {
        ok: true,
        service: "colorwarz-backend",
    })
}

async fn rules() -> Json<RulesResponse> {
    Json(RulesResponse {
        board_size: engine::BOARD_SIZE,
        threshold: engine::THRESHOLD,
        red_starts_at: [1, 1],
        blue_starts_at: [3, 3],
        red_first: true,
        placement: "add one ball to a cell currently owned by the player",
        border_leak: true,
        win_guard: "winner checks begin after both players have taken at least one turn",
    })
}

async fn create_game(
    State(state): State<AppState>,
    Json(request): Json<CreateGameRequest>,
) -> Json<CreateGameResponse> {
    let game_id = Uuid::new_v4();
    let board = BoardState::new();
    let (events, _) = broadcast::channel(128);

    let session = GameSession {
        board: board.clone(),
        red_player_id: request.red_player_id,
        blue_player_id: request.blue_player_id,
        events,
    };

    state.games.write().await.insert(game_id, session);

    Json(CreateGameResponse {
        game_id,
        state: board,
    })
}

async fn get_game(
    State(state): State<AppState>,
    Path(game_id): Path<Uuid>,
) -> Result<Json<GameSnapshot>, ApiError> {
    let games = state.games.read().await;
    let session = games.get(&game_id).ok_or(ApiError::GameNotFound)?;

    Ok(Json(GameSnapshot {
        game_id,
        red_player_id: session.red_player_id.clone(),
        blue_player_id: session.blue_player_id.clone(),
        state: session.board.clone(),
    }))
}

async fn post_move(
    State(state): State<AppState>,
    Path(game_id): Path<Uuid>,
    Json(game_move): Json<GameMove>,
) -> Result<Json<MoveOutcome>, ApiError> {
    let mut games = state.games.write().await;
    let session = games.get_mut(&game_id).ok_or(ApiError::GameNotFound)?;
    let outcome = engine::apply_move(&session.board, game_move)?;

    session.board = outcome.board.clone();
    let _ = session.events.send(ServerMessage::MoveAccepted {
        game_id,
        outcome: outcome.clone(),
    });

    if let Some(winner) = session.board.winner {
        let _ = session.events.send(ServerMessage::GameOver {
            game_id,
            winner,
            state: session.board.clone(),
        });
    }

    Ok(Json(outcome))
}

async fn websocket(
    State(state): State<AppState>,
    Path(game_id): Path<Uuid>,
    ws: WebSocketUpgrade,
) -> Result<Response, ApiError> {
    if !state.games.read().await.contains_key(&game_id) {
        return Err(ApiError::GameNotFound);
    }

    Ok(ws
        .on_upgrade(move |socket| handle_socket(socket, state, game_id))
        .into_response())
}

async fn handle_socket(socket: WebSocket, state: AppState, game_id: Uuid) {
    let (mut sender, mut receiver) = socket.split();
    let mut events = {
        let games = state.games.read().await;
        match games.get(&game_id) {
            Some(session) => {
                let snapshot = ServerMessage::GameState {
                    game_id,
                    state: session.board.clone(),
                };
                if let Err(err) = sender.send(json_message(&snapshot)).await {
                    warn!(%game_id, %err, "failed to send initial game state");
                    return;
                }
                session.events.subscribe()
            }
            None => return,
        }
    };

    loop {
        tokio::select! {
            inbound = receiver.next() => {
                match inbound {
                    Some(Ok(Message::Text(text))) => {
                        if let Err(err) = handle_client_text(&state, game_id, text.as_str(), &mut sender).await {
                            warn!(%game_id, %err, "websocket client message failed");
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => {
                        notify_disconnect(&state, game_id).await;
                        return;
                    }
                    Some(Ok(Message::Ping(bytes))) => {
                        if sender.send(Message::Pong(bytes)).await.is_err() {
                            return;
                        }
                    }
                    Some(Ok(_)) => {}
                    Some(Err(err)) => {
                        warn!(%game_id, %err, "websocket receive failed");
                        notify_disconnect(&state, game_id).await;
                        return;
                    }
                }
            }
            event = events.recv() => {
                match event {
                    Ok(message) => {
                        if sender.send(json_message(&message)).await.is_err() {
                            return;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(skipped)) => {
                        warn!(%game_id, skipped, "websocket receiver lagged");
                    }
                    Err(broadcast::error::RecvError::Closed) => return,
                }
            }
        }
    }
}

async fn handle_client_text(
    state: &AppState,
    game_id: Uuid,
    text: &str,
    sender: &mut futures_util::stream::SplitSink<WebSocket, Message>,
) -> Result<(), serde_json::Error> {
    let message = serde_json::from_str::<ClientMessage>(text)?;

    match message {
        ClientMessage::JoinGame { player_id } => {
            if let Some(player_id) = player_id {
                info!(%game_id, %player_id, "player joined websocket game");
            }
            if let Some(snapshot) = current_game_state(state, game_id).await {
                let _ = sender.send(json_message(&snapshot)).await;
            }
        }
        ClientMessage::PlaceBall { row, col } => {
            let response = apply_socket_move(state, game_id, GameMove { row, col }).await;
            if let Some(response) = response {
                let _ = sender.send(json_message(&response)).await;
            }
        }
        ClientMessage::Resign { player } => {
            let response = resign_game(state, game_id, player).await;
            if let Some(response) = response {
                let _ = sender.send(json_message(&response)).await;
            }
        }
        ClientMessage::Ping => {
            let _ = sender.send(json_message(&ServerMessage::Pong)).await;
        }
    }

    Ok(())
}

async fn current_game_state(state: &AppState, game_id: Uuid) -> Option<ServerMessage> {
    let games = state.games.read().await;
    games.get(&game_id).map(|session| ServerMessage::GameState {
        game_id,
        state: session.board.clone(),
    })
}

async fn apply_socket_move(
    state: &AppState,
    game_id: Uuid,
    game_move: GameMove,
) -> Option<ServerMessage> {
    let mut games = state.games.write().await;
    let session = games.get_mut(&game_id)?;

    match engine::apply_move(&session.board, game_move) {
        Ok(outcome) => {
            session.board = outcome.board.clone();
            let message = ServerMessage::MoveAccepted {
                game_id,
                outcome: outcome.clone(),
            };
            let _ = session.events.send(message);

            if let Some(winner) = session.board.winner {
                let game_over = ServerMessage::GameOver {
                    game_id,
                    winner,
                    state: session.board.clone(),
                };
                let _ = session.events.send(game_over);
            }

            None
        }
        Err(err) => Some(ServerMessage::MoveRejected {
            reason: err.to_string(),
        }),
    }
}

async fn resign_game(state: &AppState, game_id: Uuid, player: Player) -> Option<ServerMessage> {
    let mut games = state.games.write().await;
    let session = games.get_mut(&game_id)?;

    if session.board.finished {
        return Some(ServerMessage::MoveRejected {
            reason: "game is already finished".to_string(),
        });
    }

    let winner = player.other();
    session.board.finished = true;
    session.board.winner = Some(winner);
    let message = ServerMessage::GameOver {
        game_id,
        winner,
        state: session.board.clone(),
    };
    let _ = session.events.send(message);

    None
}

async fn notify_disconnect(state: &AppState, game_id: Uuid) {
    let games = state.games.read().await;
    if let Some(session) = games.get(&game_id) {
        let _ = session
            .events
            .send(ServerMessage::OpponentDisconnected { game_id });
    }
}

fn json_message(message: &ServerMessage) -> Message {
    match serde_json::to_string(message) {
        Ok(text) => Message::Text(text.into()),
        Err(err) => {
            error!(%err, "failed to serialize websocket message");
            Message::Text(
                r#"{"type":"move_rejected","payload":{"reason":"serialization failed"}}"#.into(),
            )
        }
    }
}

fn server_addr() -> SocketAddr {
    let host = env::var("HOST").unwrap_or_else(|_| "127.0.0.1".to_string());
    let port = env::var("PORT")
        .ok()
        .and_then(|value| value.parse::<u16>().ok())
        .unwrap_or(3000);

    format!("{host}:{port}")
        .parse()
        .expect("HOST and PORT must form a valid socket address")
}

async fn shutdown_signal() {
    if let Err(err) = tokio::signal::ctrl_c().await {
        warn!(%err, "failed to listen for ctrl-c shutdown signal");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use tower::ServiceExt;

    #[tokio::test]
    async fn health_endpoint_responds() {
        let app = app(AppState {
            games: Arc::new(RwLock::new(HashMap::new())),
        });

        let response = app
            .oneshot(
                Request::builder()
                    .uri("/health")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);
    }
}
