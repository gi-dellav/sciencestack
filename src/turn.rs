//! One agent turn: spawn `zerostack -p`, stream its output into the shared
//! state, and correlate the run back to the session the next turn continues.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::Context;
use zerostack_client_sdk::Command;
use zerostack_client_sdk::asynchronous::{AsyncInstance, AsyncSessionStore};
use zerostack_client_sdk::instance::{OutputEvent, OutputObserver, SpawnOptions, Stream};

use crate::providers::{self, Settings};
use crate::{Project, SESSION_NAME, artifacts, mcp, now_secs, turns};

/// A turn is a whole scientific task: it gets half an hour before the SDK
/// kills the process group.
const TURN_TIMEOUT: Duration = Duration::from_secs(30 * 60);
/// How long to wait for the session file once the process is gone.
const SESSION_TIMEOUT: Duration = Duration::from_secs(15);
/// Cap on the live output buffer kept in memory between polls.
const STREAM_CAP: usize = 400_000;

/// Run one turn to completion and leave the outcome in the shared state.
pub async fn run(
    project: Arc<Project>,
    prompt: String,
    settings: Arc<Mutex<Settings>>,
    mcp: Arc<Mutex<mcp::Settings>>,
) {
    let outcome = run_turn(&project, &prompt, &settings, &mcp).await;
    let mut inner = project.inner.lock().unwrap();
    inner.running = false;
    if let Err(error) = outcome {
        inner.error = Some(format!("{error:#}"));
    }
    inner.turn += 1;
}

async fn run_turn(
    project: &Arc<Project>,
    prompt: &str,
    settings: &Arc<Mutex<Settings>>,
    mcp: &Arc<Mutex<mcp::Settings>>,
) -> anyhow::Result<()> {
    let started = now_secs();
    let before = artifacts::snapshot(&project.artifacts);
    let (session, access) = {
        let inner = project.inner.lock().unwrap();
        (inner.session.clone(), inner.access)
    };

    let base = Command::from_binary(&project.binary)
        .print()
        .permission(access.permission())
        .cwd(&project.root);
    // Provider, model and API key come from the UI; anything left unset stays
    // zerostack's own config.
    let base = {
        let settings = settings.lock().unwrap().clone();
        let base = settings.apply(base, &providers::providers(&providers::read_config()));
        mcp::apply(&mcp.lock().unwrap(), base)
    };
    let store = AsyncSessionStore::for_command(&base);

    // A new conversation is correlated by name, so remember the sessions that
    // already carry it; a continued one is correlated by its id.
    let known: Vec<String> = match &session {
        Some(_) => Vec::new(),
        None => store
            .find_all_by_name(SESSION_NAME)
            .await?
            .into_iter()
            .map(|session| session.id)
            .collect(),
    };

    let command = match &session {
        Some(id) => base.session(id),
        None => base.name(SESSION_NAME),
    }
    .message(prompt);

    // The observer sees every chunk from the first byte, unlike
    // `subscribe_output`, which starts at the moment it is called.
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<OutputEvent>();
    let mut options = SpawnOptions::new();
    options.output_observer = Some(OutputObserver::new(move |event| {
        let _ = tx.send(event);
    }));

    let mut instance = AsyncInstance::spawn(&command, options).await?;

    let live = project.clone();
    let drain = tokio::spawn(async move {
        while let Some(event) = rx.recv().await {
            let mut inner = live.inner.lock().unwrap();
            match event.stream {
                Stream::Stdout => push_tail(&mut inner.stream, &event.text),
                Stream::Stderr => push_tail(&mut inner.stderr, &event.text),
                _ => {}
            }
        }
    });

    let status = instance.wait(Some(TURN_TIMEOUT)).await;
    let output = instance.output().await;
    // Dropping the instance drops the observer, which closes the channel and
    // lets the drain task finish.
    drop(instance);
    let _ = drain.await;

    {
        let mut inner = project.inner.lock().unwrap();
        inner.stream = tail(&output.stdout);
        inner.stderr = tail(&output.stderr);
    }
    let status = status.context("waiting for zerostack")?;

    let record = match &session {
        Some(id) => store.wait_for_id(id, SESSION_TIMEOUT).await?,
        None => {
            store
                .wait_for_name_excluding(SESSION_NAME, &known, SESSION_TIMEOUT)
                .await?
        }
    };

    let now = now_secs();
    let mut error = None;
    let session_id;
    {
        let mut inner = project.inner.lock().unwrap();
        match record {
            Some(record) => {
                inner.record_session(&record.id, prompt, now);
                session_id = Some(record.id);
            }
            None => {
                session_id = session;
                error = Some(
                    "the run finished but its session file was not found, so the \
                     conversation cannot be continued; start a new session"
                        .into(),
                );
                inner.error = error.clone();
            }
        }
        if !status.success {
            let code = status
                .code
                .map(|code| code.to_string())
                .unwrap_or_else(|| "a signal".into());
            error = Some(format!("zerostack exited with {code}"));
            inner.error = error.clone();
        }
    }
    let after = artifacts::snapshot(&project.artifacts);
    project.record(turns::Turn {
        n: 0,
        kind: turns::Kind::Prompt,
        prompt: prompt.to_string(),
        session: session_id,
        access,
        started,
        finished: now,
        ok: status.success,
        code: status.code,
        error,
        artifacts: artifacts::changed(&before, &after),
    });
    project.save();
    Ok(())
}

fn push_tail(buffer: &mut String, chunk: &str) {
    buffer.push_str(chunk);
    if buffer.len() > STREAM_CAP {
        *buffer = tail(buffer);
    }
}

/// Last [`STREAM_CAP`] bytes of `text`, cut on a char boundary.
fn tail(text: &str) -> String {
    if text.len() <= STREAM_CAP {
        return text.to_string();
    }
    let mut start = text.len() - STREAM_CAP;
    while !text.is_char_boundary(start) {
        start += 1;
    }
    text[start..].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tail_keeps_the_end_and_stays_on_char_boundaries() {
        let text = "à".repeat(STREAM_CAP);
        let cut = tail(&text);
        assert!(cut.len() <= STREAM_CAP);
        assert!(cut.chars().all(|c| c == 'à'));
    }

    #[test]
    fn push_tail_bounds_the_buffer() {
        let mut buffer = String::new();
        for _ in 0..100 {
            push_tail(&mut buffer, &"x".repeat(10_000));
        }
        assert!(buffer.len() <= STREAM_CAP);
        assert_eq!(buffer.len(), STREAM_CAP);
    }
}
