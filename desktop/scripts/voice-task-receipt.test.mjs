import test from 'node:test';
import assert from 'node:assert/strict';
import { readFile, mkdtemp, writeFile, rm } from 'node:fs/promises';
import { execFileSync, spawnSync } from 'node:child_process';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

test('P13: voice-task receipt follows actual dispatch, including errors after dispatch', async () => {
  const pipeline = await readFile(new URL('../src-tauri/src/pipeline.rs', import.meta.url), 'utf8');
  const start = pipeline.indexOf('    let current_settings = Settings::load();', pipeline.indexOf('fn process_voice_task('));
  const end = pipeline.indexOf('    // A settings or consent change', start);
  assert.ok(start >= 0 && end > start);
  const receipt = pipeline.slice(end, pipeline.indexOf('    let delivery_id', end));
  const helperStart = pipeline.indexOf('fn voice_task_settings_current(');
  const helper = helperStart >= 0 ? pipeline.slice(helperStart, pipeline.indexOf('\n}\n', helperStart) + 2) : '';
  const predicate = receipt.match(/if (\w+) \{\n        let fields = if rewrite/)[1];
  const dir = await mkdtemp(join(tmpdir(), 'shuotype-voice-receipt-'));
  try {
    const harness = `#![allow(dead_code, unused_variables)]
use std::sync::atomic::{AtomicBool, Ordering};
static SENT: AtomicBool = AtomicBool::new(false);
struct Settings; impl Settings {fn load()->Self{Self}}
struct Task {selected: String, target_language: &'static str}
fn async_feedback_allowed(_: (), _: u64, _: &AtomicBool)->bool{true}
mod polish {
    pub struct Failure {pub request_started: bool}
    pub fn task_cloud_ready(_: &crate::Settings, _: bool)->bool{true}
    pub fn endpoint_origin(_: &crate::Settings)->Option<String>{Some("https://example.invalid".into())}
    pub fn generate_voice_task(_: &crate::Settings, _: bool, _: &str, _: &str, _: &str, _: &str, _: &crate::AtomicBool)->Result<String,Failure>{Err(Failure{request_started:crate::SENT.load(crate::Ordering::SeqCst)})}
    pub fn http_fallback_detail(_: &Result<String,Failure>)->Option<()>{None}
    pub fn http_request_started(result: &Result<String,Failure>)->bool{match result {Ok(_)=>true,Err(e)=>e.request_started}}
}
${helper}
fn receipt_sent(rewrite: bool)->bool {
    let settings = &Settings; let core = (); let session = 1; let cancel = &AtomicBool::new(false);
    let task = Task{selected:"選取".into(),target_language:"en"}; let instruction = "語音"; let surface = "neutral";
${pipeline.slice(start,end)}
    ${predicate}
}
#[test] fn missing_key_before_dispatch_has_no_receipt(){SENT.store(false,Ordering::SeqCst); assert!(!receipt_sent(true)); assert!(!receipt_sent(false));}
#[test] fn error_after_dispatch_retains_receipt(){SENT.store(true,Ordering::SeqCst); assert!(receipt_sent(true)); assert!(receipt_sent(false));}
`;
    await writeFile(join(dir, 'receipt.rs'), harness);
    execFileSync('rustc', ['--edition=2021', '--test', join(dir, 'receipt.rs'), '-o', join(dir, 'receipt')]);
    const run = spawnSync(join(dir, 'receipt'), ['--test-threads=1'], { encoding: 'utf8' });
    assert.equal(run.status, 0, run.stdout + run.stderr);
  } finally { await rm(dir, { recursive: true, force: true }); }
});
