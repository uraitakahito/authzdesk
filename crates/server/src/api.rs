//! 判定の API の handler（定義から作った骨 `authzdesk_sdk` の操作）。
//!
//! 資格は、骨の前の層（[`crate::auth`]）が確かめ、使い手を [`App`] として要求に付ける。
use std::collections::HashMap;

use authzdesk_sdk::error::{CheckBatchError, CheckError, GetHealthError};
use authzdesk_sdk::input::{CheckBatchInput, CheckInput, GetHealthInput};
use authzdesk_sdk::model::{CheckResult, ItemError};
use authzdesk_sdk::output::{CheckBatchOutput, CheckOutput, GetHealthOutput};
use aws_smithy_http_server::Extension;

use crate::check::{Checker, Outcome, Refusal};
use crate::decider::Question;
use crate::errors::Text;

/// 資格の使い手（[`crate::auth`] が付ける）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct App(pub String);

/// 要求ごとの締め切り（[`crate::auth`] が、要求を受けた時に決めて付ける）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Deadline(pub tokio::time::Instant);

fn values(text: &Text) -> Option<HashMap<String, i64>> {
    text.n()
        .map(|n| HashMap::from([("n".to_owned(), i64::try_from(n).unwrap_or(i64::MAX))]))
}

fn unavailable(refusal: Refusal) -> authzdesk_sdk::error::Unavailable {
    let text = match refusal {
        Refusal::Overloaded => Text::new("errors.overloaded"),
        Refusal::Unavailable => Text::new("errors.unavailable"),
    };
    authzdesk_sdk::error::Unavailable {
        message: text.to_string(),
        code: text.key().to_owned(),
        values: values(&text),
    }
}

fn item_error(key: &'static str) -> ItemError {
    let text = Text::new(key);
    ItemError {
        code: key.to_owned(),
        message: text.to_string(),
    }
}

/// `GET /healthz` の操作（骨が求めるので置く。道は手で書いた `/healthz` が答える）。
pub async fn get_health(_input: GetHealthInput) -> Result<GetHealthOutput, GetHealthError> {
    Ok(GetHealthOutput {
        status: "ok".to_owned(),
        version: authzdesk_core::VERSION.to_owned(),
        now: aws_smithy_types::DateTime::from(std::time::SystemTime::now()),
    })
}

/// `POST /api/check`。
pub async fn check(
    checker: Checker,
    input: CheckInput,
    Extension(App(app)): Extension<App>,
    Extension(Deadline(deadline)): Extension<Deadline>,
) -> Result<CheckOutput, CheckError> {
    let question = Question {
        subject: input.subject,
        relation: input.relation.as_str().to_owned(),
        area: input.area,
    };
    let outcome = checker
        .decide(&app, std::slice::from_ref(&question), deadline, false)
        .await
        .map_err(|r| CheckError::Unavailable(unavailable(r)))?;
    match outcome.first() {
        Some(Outcome::Allowed(allowed)) => Ok(CheckOutput { allowed: *allowed }),
        Some(Outcome::ForeignArea) => {
            let text = Text::new("errors.foreignArea");
            Err(CheckError::Forbidden(authzdesk_sdk::error::Forbidden {
                message: text.to_string(),
                code: text.key().to_owned(),
                values: None,
            }))
        }
        Some(Outcome::Unavailable) | None => {
            Err(CheckError::Unavailable(unavailable(Refusal::Unavailable)))
        }
    }
}

/// `POST /api/check-batch`。受けた後の項目ごとの誤りは、その項目の `error`。
pub async fn check_batch(
    checker: Checker,
    input: CheckBatchInput,
    Extension(App(app)): Extension<App>,
    Extension(Deadline(deadline)): Extension<Deadline>,
) -> Result<CheckBatchOutput, CheckBatchError> {
    let questions: Vec<Question> = input
        .checks
        .into_iter()
        .map(|c| Question {
            subject: c.subject,
            relation: c.relation.as_str().to_owned(),
            area: c.area,
        })
        .collect();
    let outcomes = checker
        .decide(&app, &questions, deadline, true)
        .await
        .map_err(|r| CheckBatchError::Unavailable(unavailable(r)))?;
    let results = outcomes
        .into_iter()
        .map(|o| match o {
            Outcome::Allowed(allowed) => CheckResult::Allowed(allowed),
            Outcome::ForeignArea => CheckResult::Error(item_error("errors.foreignArea")),
            Outcome::Unavailable => CheckResult::Error(item_error("errors.unavailable")),
        })
        .collect();
    Ok(CheckBatchOutput { results })
}
