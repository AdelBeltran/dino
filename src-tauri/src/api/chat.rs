use crate::state::AppState;
use axum::Router;

pub fn router() -> Router<AppState> {
    Router::new()
}

pub fn on_startup(_state: AppState) {}
