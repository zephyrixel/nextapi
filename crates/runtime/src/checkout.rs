use crate::{Error, sealing::Sealer};
use core_types::OrderId;
use payments::Rail;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum StoredAction {
    QrCode {
        value: String,
    },
    Redirect {
        url: String,
    },
    Component {
        reference: String,
    },
    WechatAuthorization,
    WechatBridge {
        app_id: String,
        timestamp: String,
        nonce: String,
        package: String,
        signature: String,
    },
    Pending,
}

pub fn seal(sealing: &Sealer, id: OrderId, action: commerce::CheckoutAction) -> Option<Vec<u8>> {
    let action = match action {
        commerce::CheckoutAction::QrCode(value) => StoredAction::QrCode { value },
        commerce::CheckoutAction::Redirect(url) => StoredAction::Redirect { url },
        commerce::CheckoutAction::Component { reference } => StoredAction::Component { reference },
        commerce::CheckoutAction::Pending => StoredAction::Pending,
        commerce::CheckoutAction::WechatBridge(bridge) => StoredAction::WechatBridge {
            app_id: bridge.app_id,
            timestamp: bridge.timestamp,
            nonce: bridge.nonce,
            package: bridge.package,
            signature: bridge.signature,
        },
    };
    sealing
        .seal(
            format!("checkout/{}", id.get()).as_bytes(),
            serde_json::to_vec(&action).ok()?,
        )
        .ok()
}

fn open(sealing: &Sealer, id: i64, sealed: &mut [u8]) -> Result<StoredAction, Error> {
    let bytes = sealing.open(format!("checkout/{id}").as_bytes(), sealed)?;
    serde_json::from_slice(bytes).map_err(|_| Error::Unavailable)
}

pub mod wechat;

#[cfg(feature = "fixtures")]
pub mod simulated;

pub mod orders;

#[derive(Clone)]
pub struct Channel {
    pub rails: Arc<[Rail]>,
    pub sealing: Arc<Sealer>,
}
