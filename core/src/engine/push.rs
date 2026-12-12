use super::*;
use crate::push_wire::{digest, seal, Change, Request, RELAYS, REQUEST};
use futures_util::{stream::FuturesUnordered, StreamExt};
#[path = "../push_exchange.rs"]
mod transport;

fn invalid() -> NosnyaError {
    NosnyaError::Msg("通知の登録に失敗しました".into())
}

impl Engine {
    pub(super) fn sync_installation(
        &self,
        service: &str,
        secret: &str,
        body: String,
        challenge: Option<String>,
        account: Option<String>,
    ) -> Result<String, NosnyaError> {
        let service = PublicKey::from_hex(service).map_err(|_| invalid())?;
        let device = Keys::parse(secret).map_err(|_| invalid())?;
        let change: Change = serde_json::from_str(&body).map_err(|_| invalid())?;
        let revision = digest(service, device.public_key(), &body);
        let proof = if change.settings.is_some() {
            let signer = self.keys.lock().unwrap().clone().ok_or_else(invalid)?;
            if Some(signer.pubkey().to_hex()) != account {
                return Err(invalid());
            }
            let builder = EventBuilder::new(Kind::Custom(REQUEST), revision.clone());
            let ev = match signer {
                Signer::ReadOnly(_) => return Err(invalid()),
                Signer::Local(k) => builder.finalize(&k)?,
                Signer::Remote(r) => {
                    let unsigned = builder.finalize_unsigned(r.user_pubkey());
                    let expected = unsigned.compute_id();
                    let ev = self.rt.block_on(r.sign(unsigned)).map_err(|_| invalid())?;
                    if ev.id != expected || ev.verify().is_err() {
                        return Err(invalid());
                    }
                    ev
                }
            };
            if self.my_pubkey() != account {
                return Err(invalid());
            }
            Some(ev.as_json())
        } else {
            None
        };
        let event = seal(
            &device,
            service,
            REQUEST,
            &Request {
                body,
                proof,
                challenge,
            },
        )
        .ok_or_else(invalid)?;
        self.rt.block_on(async {
            let mut jobs = RELAYS
                .into_iter()
                .map(|url| {
                    let (event, device, revision) = (&event, &device, revision.as_str());
                    tokio::time::timeout(Duration::from_secs(10), async move {
                        let (ws, _) = crate::tls::connect_ws(url).await.ok()?;
                        transport::exchange(ws, event, device, service, revision).await
                    })
                })
                .collect::<FuturesUnordered<_>>();
            while let Some(result) = jobs.next().await {
                if let Ok(Some(status)) = result {
                    return Ok(format!("{status}:{revision}"));
                }
            }
            Err(invalid())
        })
    }
}
