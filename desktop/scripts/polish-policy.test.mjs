import test from 'node:test';
import assert from 'node:assert/strict';
import { readFile, mkdtemp, writeFile, rm } from 'node:fs/promises';
import { execFileSync, spawnSync } from 'node:child_process';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

// Execute the production dispatch/adoption entry point with an in-memory policy
// and generator. No endpoint, model, credential or personal config is accessed.
test('P01: revoked policy skips dispatch and rejects a late result', async () => {
  const source = await readFile(new URL('../src-tauri/src/polish.rs', import.meta.url), 'utf8');
  const start = source.indexOf('pub fn transform_with_cancel_and_terms(');
  const end = source.indexOf('\nimpl Polisher {', start);
  const helperStart = source.indexOf('// Shared HTTP policy');
  const helperEnd = source.indexOf('\npub fn transform(', helperStart);
  const pollStart = source.indexOf('                let guarded_request = std::future::poll_fn(');
  const pollClose = '\n                });';
  const pollEnd = source.indexOf(pollClose, pollStart) + pollClose.length;
  assert.ok(pollStart >= 0 && pollEnd > pollStart + pollClose.length);
  const dir = await mkdtemp(join(tmpdir(), 'shuotype-polish-policy-'));
  try {
    const harness = `#![allow(dead_code, unused_variables, private_interfaces)]
use std::sync::{Mutex, atomic::{AtomicBool,AtomicU64,Ordering}};
#[derive(Clone,Copy,PartialEq)] enum PolishMode {Raw,Correct,Organize,Intent}
#[derive(Clone)] struct Settings {pub raw: std::collections::BTreeMap<&'static str,u64>}
impl Settings {
 fn load()->Self{CURRENT.lock().unwrap().clone().unwrap()}
 fn llm_provider(&self)->String{if self.raw.get("local")==Some(&1){"builtin".into()}else{"custom".into()}}
 fn polish_mode(&self)->PolishMode{PolishMode::Organize}
 fn intent_cursor_context(&self)->bool{true}
}
mod settings {pub fn config_path()->std::path::PathBuf{std::path::PathBuf::from("/nonexistent/shuotype-polish-policy-test/config.json")}}
enum ExecutionLocation {Cloud,OnDevice}
fn execution_location(s:&Settings)->ExecutionLocation{if s.llm_provider()=="builtin"{ExecutionLocation::OnDevice}else{ExecutionLocation::Cloud}}
static CURRENT: Mutex<Option<Settings>> = Mutex::new(None);
static EPOCH: AtomicU64 = AtomicU64::new(1);
static CALLS: AtomicU64 = AtomicU64::new(0);
static REVOKE: AtomicBool = AtomicBool::new(false);
mod codex {
 pub fn policy_snapshot<T>(read: impl FnOnce()->T)->(T,u64){(read(),crate::EPOCH.load(crate::Ordering::SeqCst))}
 pub fn with_policy_permit<T>(epoch:u64,action:impl FnOnce()->Result<T,String>)->Result<T,String>{if epoch != crate::EPOCH.load(crate::Ordering::SeqCst){Err("codex_policy_changed".into())}else{action()}}
}
#[derive(PartialEq,Debug)] enum PolishFallbackReason {CloudConsentRequired}
struct Metadata {http_request_started: bool}
struct PolishResult {text:String,metadata:Metadata}
fn fallback_result(_: &Settings,text:&str,_:PolishFallbackReason)->PolishResult{PolishResult{text:text.into(),metadata:Metadata{http_request_started:false}}}
fn transform_codex_with_cancel(_: &Settings,_:&str,_:&[String],_:&[String],_:&AtomicBool)->PolishResult{unreachable!()}
struct Polisher;
impl Polisher {
 fn generate_candidate_with_cancel(&self,_:PolishMode,_:&str,_:&str,_:&AtomicBool)->Result<String,String>{generate()}
 fn generate_candidate_with_policy(&self,_:PolishMode,_:&str,_:&str,_:&AtomicBool,_:Option<&PolishPolicy<'_>>)->Result<String,String>{generate()}
}
fn generate()->Result<String,String>{CALLS.fetch_add(1,Ordering::SeqCst); if REVOKE.load(Ordering::SeqCst){EPOCH.fetch_add(1,Ordering::SeqCst);} Ok("晚到結果".into())}
fn transform_with(settings:&Settings,text:&str,context:&str,f:impl FnOnce(&Polisher,PolishMode,&str,&str)->Result<String,String>)->PolishResult{PolishResult{text:f(&Polisher,settings.polish_mode(),text,context).unwrap(),metadata:Metadata{http_request_started:true}}}
${helperStart >= 0 ? source.slice(helperStart,helperEnd) : "struct PolishPolicy<'a>(&'a Settings);"}
${source.slice(start,end)}
#[derive(Debug)] struct HttpFailure;
enum HttpFailureKind {Cancelled}
impl HttpFailure {fn new(_:HttpFailureKind,_:Option<u16>)->Self{Self}}
struct PendingRequest;
impl std::future::Future for PendingRequest {
 type Output=Result<String,HttpFailure>;
 fn poll(self: std::pin::Pin<&mut Self>,_: &mut std::task::Context<'_>)->std::task::Poll<Self::Output>{CALLS.fetch_add(1,Ordering::SeqCst); std::task::Poll::Pending}
}
fn check_transport_poll(revoke_before_first_poll: bool) {
 use std::future::Future;
 let initial=Settings{raw: [("context_enabled",1)].into()}; *CURRENT.lock().unwrap()=Some(initial.clone());
 let epoch=EPOCH.load(Ordering::SeqCst); CALLS.store(0,Ordering::SeqCst);
 let policy=PolishPolicy::new(&initial,epoch); let policy=Some(&policy);
 let mut request=Box::pin(PendingRequest);
 ${source.slice(pollStart,pollEnd)}
 let mut guarded_request=Box::pin(guarded_request);
 let mut cx=std::task::Context::from_waker(std::task::Waker::noop());
 if !revoke_before_first_poll {assert!(guarded_request.as_mut().poll(&mut cx).is_pending());}
 EPOCH.fetch_add(1,Ordering::SeqCst);
 assert!(matches!(guarded_request.as_mut().poll(&mut cx),std::task::Poll::Ready(Err(_))));
 assert_eq!(CALLS.load(Ordering::SeqCst),if revoke_before_first_poll {0} else {1});
}
#[test] fn revoke_before_first_http_poll_prevents_dispatch(){check_transport_poll(true);}
#[test] fn revoke_drops_in_flight_http_future_without_polling_again(){check_transport_poll(false);}

#[test] fn local_synthetic_examples_keep_explicit_settings(){
 let initial=Settings{raw: [("context_enabled",1),("local",1)].into()};
 *CURRENT.lock().unwrap()=Some(Settings{raw: [("context_enabled",0)].into()});
 REVOKE.store(false,Ordering::SeqCst); CALLS.store(0,Ordering::SeqCst);
 let result=transform_with_cancel_and_terms(&initial,"原文","",&[],&[],&AtomicBool::new(false));
 assert_eq!(result.text,"晚到結果"); assert_eq!(CALLS.load(Ordering::SeqCst),1);
}
#[test] fn pipeline_local_polish_still_observes_revocation(){
 let initial=Settings{raw: [("context_enabled",1),("local",1)].into()};
 *CURRENT.lock().unwrap()=Some(Settings{raw: [("context_enabled",0)].into()}); CALLS.store(0,Ordering::SeqCst);
 let result=transform_with_optional_policy(&initial,"原文","PRIVATE",&[],&[],&AtomicBool::new(false),Some(EPOCH.load(Ordering::SeqCst)));
 assert_eq!(result.text,"原文"); assert_eq!(CALLS.load(Ordering::SeqCst),0);
}
#[test] fn revoked_settings_skip_generation(){
 let initial=Settings{raw: [("context_enabled",1)].into()};
 *CURRENT.lock().unwrap()=Some(Settings{raw: [("context_enabled",0)].into()});
 CALLS.store(0,Ordering::SeqCst); REVOKE.store(false,Ordering::SeqCst);
 let result=transform_with_cancel_and_terms(&initial,"原文","PRIVATE",&[],&[],&AtomicBool::new(false));
 assert_eq!(result.text,"原文"); assert_eq!(CALLS.load(Ordering::SeqCst),0);
}
#[test] fn revoked_and_reenabled_before_stt_finishes_stays_revoked(){
 let initial=Settings{raw: [("context_enabled",1)].into()}; *CURRENT.lock().unwrap()=Some(initial.clone());
 let old=EPOCH.fetch_add(1,Ordering::SeqCst); CALLS.store(0,Ordering::SeqCst); REVOKE.store(false,Ordering::SeqCst);
 let result=transform_with_optional_policy(&initial,"原文","PRIVATE",&[],&[],&AtomicBool::new(false),Some(old));
 assert_eq!(result.text,"原文"); assert_eq!(CALLS.load(Ordering::SeqCst),0);
}
#[test] fn revoked_generation_rejects_late_result(){
 let initial=Settings{raw: [("context_enabled",1)].into()}; *CURRENT.lock().unwrap()=Some(initial.clone());
 REVOKE.store(true,Ordering::SeqCst);
 let result=transform_with_cancel_and_terms(&initial,"原文","PRIVATE",&[],&[],&AtomicBool::new(false));
 assert_eq!(result.text,"原文"); assert!(result.metadata.http_request_started);
}
`;
    await writeFile(join(dir, 'policy.rs'), harness);
    execFileSync('rustc', ['--edition=2021', '--test', join(dir, 'policy.rs'), '-o', join(dir, 'policy')]);
    const run = spawnSync(join(dir, 'policy'), ['--test-threads=1'], { encoding: 'utf8' });
    assert.equal(run.status, 0, run.stdout + run.stderr);
  } finally { await rm(dir, { recursive: true, force: true }); }
});
