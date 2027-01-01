pub const SEEDANCE: &str = "/contents/generations/tasks";
pub(super) fn is_path(path: &str) -> bool {
    [
        "/videos",
        "/files",
        "/tts",
        "/stt",
        "/custom-voices",
        "/realtime",
        SEEDANCE,
        "/v3/contents/generations/tasks",
        "/api/v3/contents/generations/tasks",
    ]
    .iter()
    .any(|base| {
        path.strip_prefix(base)
            .is_some_and(|s| s.is_empty() || s.starts_with('/'))
    })
}

use axum::{Router, routing::MethodRouter};

/// Each method is bound once so its aliases share limits and request state.
pub struct Endpoints {
    pub upload: MethodRouter,
    pub file: MethodRouter,
    pub speech: MethodRouter,
    pub transcribe: MethodRouter,
    pub voices: MethodRouter,
    pub voice: MethodRouter,
    pub voice_preview: MethodRouter,
    pub realtime: MethodRouter,
    pub create: MethodRouter,
    pub status: MethodRouter,
    pub content: MethodRouter,
    pub seedance_status: MethodRouter,
}

impl Endpoints {
    pub fn routes(self) -> Router {
        let mut router = Router::new();
        for prefix in ["", "/v1"] {
            router = router
                .route(&format!("{prefix}/files"), self.upload.clone())
                .route(&format!("{prefix}/files/{{id}}"), self.file.clone())
                .route(&format!("{prefix}/tts"), self.speech.clone())
                .route(&format!("{prefix}/stt"), self.transcribe.clone())
                .route(&format!("{prefix}/custom-voices"), self.voices.clone())
                .route(
                    &format!("{prefix}/custom-voices/{{id}}"),
                    self.voice.clone(),
                )
                .route(
                    &format!("{prefix}/custom-voices/{{id}}/audio"),
                    self.voice_preview.clone(),
                )
                .route(&format!("{prefix}/realtime"), self.realtime.clone());
            for action in ["", "/generations", "/edits", "/extensions"] {
                let path = format!("{prefix}/videos{action}");
                router = router
                    .route(&path, self.create.clone())
                    .route(&format!("{path}/{{id}}"), self.status.clone())
                    .route(&format!("{path}/{{id}}/content"), self.content.clone());
            }
        }
        for prefix in ["", "/v1", "/v3", "/api/v3"] {
            let path = format!("{prefix}{SEEDANCE}");
            router = router
                .route(&path, self.create.clone())
                .route(&format!("{path}/{{id}}"), self.seedance_status.clone())
                .route(&format!("{path}/{{id}}/content"), self.content.clone());
        }
        router
    }
}

pub struct Images {
    pub edit_image: MethodRouter,
    pub generate_image: MethodRouter,
    pub queue_image: MethodRouter,
    pub image_batch: MethodRouter,
    pub cancel_batch: MethodRouter,
    pub batch_content: MethodRouter,
    pub image_task: MethodRouter,
    pub cancel_task: MethodRouter,
    pub task_content: MethodRouter,
}

impl Images {
    pub fn routes(self) -> Router {
        Router::new()
            .route("/v1/images/edits", self.edit_image)
            .route("/v1/images/generations", self.generate_image)
            .route("/v1/images/generations/async", self.queue_image)
            .route("/v1/images/batches/{id}", self.image_batch)
            .route("/v1/images/batches/{id}/cancel", self.cancel_batch)
            .route("/v1/images/batches/{id}/content", self.batch_content)
            .route("/v1/images/tasks/{id}", self.image_task)
            .route("/v1/images/tasks/{id}/cancel", self.cancel_task)
            .route("/v1/images/tasks/{id}/content", self.task_content)
    }
}
