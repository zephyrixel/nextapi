use crate::http::{
    dto::{Reference, datetime},
    error::{Error, ErrorEnvelope},
    page::Page,
    session::{Admin, User},
    write::{authenticated, revision, text, typed_id},
};
use application::announcements::{
    Announcement, BulletinBoard, Publication, Publish as Publisher, validate_body,
};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post, put},
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

type Result<T> = std::result::Result<T, Error>;

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Publish {
    title: String,
    body: String,
    expires_at: String,
    group_id: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct Bulletin {
    id: String,
    revision: String,
    title: String,
    body: String,
    group_id: Option<String>,
    expires_at: String,
    seen: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    readers: Option<i64>,
}

impl From<Announcement> for Bulletin {
    fn from(n: Announcement) -> Self {
        Self {
            id: n.id.to_string(),
            revision: n.revision.to_string(),
            title: n.title,
            body: n.body,
            group_id: n.group_id.map(|v| v.to_string()),
            expires_at: n.expires_at.to_rfc3339(),
            seen: n.seen,
            readers: n.readers,
        }
    }
}

#[utoipa::path(get,path="/api/v2/announcements",tag="community",operation_id="announcements",
    responses((status=200,body=Page<Bulletin>),(status="default",body=ErrorEnvelope)))]
pub async fn list<B: BulletinBoard>(
    State(community): State<B>,
    User(actor): User,
) -> Result<Json<Page<Bulletin>>> {
    Ok(Json(
        community
            .announcements(actor.id, false)
            .await?
            .into_iter()
            .map(Bulletin::from)
            .collect(),
    ))
}

#[utoipa::path(get,path="/api/v2/admin/announcements",tag="community",operation_id="publishedAnnouncements",
    responses((status=200,body=Page<Bulletin>),(status="default",body=ErrorEnvelope)))]
pub async fn published<B: BulletinBoard>(
    State(community): State<B>,
    Admin(actor): Admin,
) -> Result<Json<Page<Bulletin>>> {
    Ok(Json(
        community
            .announcements(actor.id, true)
            .await?
            .into_iter()
            .map(Bulletin::from)
            .collect(),
    ))
}

#[utoipa::path(put,path="/api/v2/announcements/{id}/read",tag="community",operation_id="readAnnouncement",
    params(("id"=String,Path),("If-Match"=String,Header)),
    responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn read<B: BulletinBoard>(
    State(community): State<B>,
    User(actor): User,
    Path(id): Path<i64>,
    headers: HeaderMap,
) -> Result<StatusCode> {
    community
        .mark_read(actor.id, id, revision(&headers)?)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(post,path="/api/v2/admin/announcements",tag="community",operation_id="publishAnnouncement",request_body=Publish,
    params(("Idempotency-Key"=String,Header)),responses((status=200,body=Reference),(status="default",body=ErrorEnvelope)))]
pub async fn publish<B: Publisher>(
    State(announcements): State<B>,
    actor: Admin,
    headers: HeaderMap,
    Json(body): Json<Publish>,
) -> Result<Json<Reference>> {
    write(&announcements, actor, headers, None, body).await
}

#[utoipa::path(put,path="/api/v2/admin/announcements/{id}",tag="community",operation_id="editAnnouncement",request_body=Publish,
    params(("id"=String,Path),("Idempotency-Key"=String,Header),("If-Match"=String,Header)),
    responses((status=200,body=Reference),(status="default",body=ErrorEnvelope)))]
pub async fn edit<B: Publisher>(
    State(announcements): State<B>,
    actor: Admin,
    headers: HeaderMap,
    Path(id): Path<i64>,
    Json(body): Json<Publish>,
) -> Result<Json<Reference>> {
    write(&announcements, actor, headers, Some(id), body).await
}

async fn write(
    announcements: &impl Publisher,
    Admin(actor): Admin,
    headers: HeaderMap,
    target: Option<i64>,
    p: Publish,
) -> Result<Json<Reference>> {
    let cmd = authenticated(&actor, &headers, target, &p)?;
    let rev = target.map(|_| revision(&headers)).transpose()?;
    validate_body(&p.body)?;
    let publication = Publication {
        group: p.group_id.as_deref().map(typed_id).transpose()?,
        title: text(p.title)?,
        body: p.body,
        expires: datetime(&p.expires_at)?,
        revision: rev,
    };
    let revision = publication.published_revision();
    let key = announcements.publish(cmd, target, publication).await?;
    Ok(Json(Reference {
        id: key.to_string(),
        revision: revision.to_string(),
    }))
}

#[utoipa::path(delete,path="/api/v2/admin/announcements/{id}",tag="community",operation_id="withdrawAnnouncement",
    params(("id"=String,Path),("Idempotency-Key"=String,Header),("If-Match"=String,Header)),
    responses((status=204),(status="default",body=ErrorEnvelope)))]
pub async fn withdraw<B: Publisher>(
    State(announcements): State<B>,
    Admin(actor): Admin,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<StatusCode> {
    let cmd = authenticated(&actor, &headers, Some(id), &())?;
    announcements.withdraw(cmd, id, revision(&headers)?).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub fn routes<B: BulletinBoard, P: Publisher>(board: B, publisher: P) -> Router {
    Router::new()
        .route("/announcements", get(list::<B>).with_state(board.clone()))
        .route(
            "/announcements/{id}/read",
            put(read::<B>).with_state(board.clone()),
        )
        .route(
            "/admin/announcements",
            get(published::<B>)
                .with_state(board)
                .merge(post(publish::<P>).with_state(publisher.clone())),
        )
        .route(
            "/admin/announcements/{id}",
            put(edit::<P>).delete(withdraw::<P>).with_state(publisher),
        )
}
