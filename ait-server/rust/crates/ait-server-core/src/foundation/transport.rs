use serde_json::{Map as JsonMap, Value as JsonValue};

use crate::foundation::async_job_json::AsyncJobJson;

#[path = "transport/async_jobs.rs"]
mod async_jobs;
#[path = "transport/finish_request.rs"]
mod finish_request;
#[path = "transport/freshness.rs"]
mod freshness;
#[path = "transport/helpers.rs"]
mod helpers;
#[path = "transport/row.rs"]
mod row;

pub use async_jobs::{
    async_job_contract, max_attempts_for_job, normalize_async_job_payload,
    retry_delay_seconds_for_job, supported_async_job_types, AsyncJobPayloadInput,
};
pub(crate) use async_jobs::{
    async_job_contract_impl, max_attempts_for_job_impl, normalize_async_job_payload_impl,
    retry_delay_seconds_for_job_impl, supported_async_job_types_impl,
};
pub use finish_request::{
    elapsed_ms, finish_request_json, finish_request_payload, phase_timings_from_result,
    FINISH_REQUEST_CONTRACT, FINISH_REQUEST_LEGACY_REFERENCE_MODULE,
};
pub(crate) use finish_request::{finish_request_payload_impl, phase_timings_from_result_impl};
pub use freshness::{finish_commit_alignment, finish_freshness_result};
pub use row::row_to_job;
pub(crate) use row::row_to_job_impl;

use helpers::*;
