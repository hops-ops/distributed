//! Framework saga that delivers one drip notification intent.

use std::time::Duration;

use distributed::saga::{SagaAction, SagaCommand, SagaDefinition, SagaError, SagaStep};
use serde::{Deserialize, Serialize};

use super::campaign::{NotificationIntent, DRIP_CANCEL_NOTIFY_COMMAND, DRIP_NOTIFY_COMMAND};

/// Saga data for dispatching one notification intent.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DripNotifyData {
    pub destination: String,
    pub intent: NotificationIntent,
}

/// Framework saga: send a notification intent, compensate by cancelling it.
pub struct DripNotifySaga;

impl SagaDefinition for DripNotifySaga {
    const SAGA_TYPE: &'static str = "toolkit.drip_notify";
    const REPLY_TO: &'static str = "drip-notify-saga";
    const TIMEOUT_COMMAND: &'static str = "toolkit.drip_notify.timeout";

    type Data = DripNotifyData;

    fn steps() -> &'static [SagaStep] {
        const STEPS: &[SagaStep] = &[SagaStep::new("notify", Duration::from_secs(30))];
        STEPS
    }

    fn action(step: &str, _saga_id: &str, data: &Self::Data) -> Result<SagaAction, SagaError> {
        match step {
            "notify" => SagaCommand::json(&data.destination, DRIP_NOTIFY_COMMAND, &data.intent)
                .map(Into::into),
            other => Err(SagaError::Definition(format!("unknown step {other}"))),
        }
    }

    fn compensation(
        step: &str,
        _member: usize,
        _saga_id: &str,
        data: &Self::Data,
    ) -> Result<Option<SagaCommand>, SagaError> {
        match step {
            "notify" => {
                SagaCommand::json(&data.destination, DRIP_CANCEL_NOTIFY_COMMAND, &data.intent)
                    .map(Some)
            }
            other => Err(SagaError::Definition(format!("unknown step {other}"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nurture::drip::NotificationIntent;

    #[test]
    fn notify_saga_dispatches_and_compensates_the_intent() {
        let data = DripNotifyData {
            destination: "notify-cell".into(),
            intent: NotificationIntent {
                campaign_id: "camp-1".into(),
                contact_id: "c1".into(),
                step_index: 0,
                channel: "email".into(),
                template: "welcome".into(),
            },
        };
        let action = DripNotifySaga::action("notify", "s1", &data).unwrap();
        match action {
            SagaAction::Single(command) => {
                assert_eq!(command.command_type, DRIP_NOTIFY_COMMAND);
            }
            SagaAction::FanOut(_) => panic!("expected a single notify command"),
        }
        let compensation = DripNotifySaga::compensation("notify", 0, "s1", &data)
            .unwrap()
            .unwrap();
        assert_eq!(compensation.command_type, DRIP_CANCEL_NOTIFY_COMMAND);
    }
}
