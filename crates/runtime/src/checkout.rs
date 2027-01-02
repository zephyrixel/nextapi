use crate::{Error, sealing::Sealer};
use commerce::{CheckoutAction, NextAction};
use core_types::OrderId;
use payments::Rail;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

// The stored shape predates the current order API. Keep old sealed actions readable
// independently of changes to the public response.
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

fn seal(sealing: &Sealer, id: OrderId, action: CheckoutAction) -> Option<Vec<u8>> {
    let action = match action {
        CheckoutAction::QrCode(value) => StoredAction::QrCode { value },
        CheckoutAction::Redirect(url) => StoredAction::Redirect { url },
        CheckoutAction::Component { reference } => StoredAction::Component { reference },
        CheckoutAction::Pending => StoredAction::Pending,
        CheckoutAction::WechatBridge(bridge) => StoredAction::WechatBridge {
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

fn open(sealing: &Sealer, id: i64, sealed: &mut [u8]) -> Result<NextAction, Error> {
    let bytes = sealing.open(format!("checkout/{id}").as_bytes(), sealed)?;
    serde_json::from_slice::<StoredAction>(bytes)
        .map(NextAction::from)
        .map_err(|_| Error::Unavailable)
}

impl From<StoredAction> for NextAction {
    fn from(action: StoredAction) -> Self {
        let action = match action {
            StoredAction::QrCode { value } => CheckoutAction::QrCode(value),
            StoredAction::Redirect { url } => CheckoutAction::Redirect(url),
            StoredAction::Component { reference } => CheckoutAction::Component { reference },
            StoredAction::WechatAuthorization => return Self::WechatAuthorization,
            StoredAction::WechatBridge {
                app_id,
                timestamp,
                nonce,
                package,
                signature,
            } => CheckoutAction::WechatBridge(commerce::Bridge {
                app_id,
                timestamp,
                nonce,
                package,
                signature,
            }),
            StoredAction::Pending => CheckoutAction::Pending,
        };
        Self::Checkout(action)
    }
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
