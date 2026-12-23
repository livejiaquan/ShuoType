import test from 'node:test';
import assert from 'node:assert/strict';
import { readFile, mkdtemp, writeFile, rm } from 'node:fs/promises';
import { execFileSync, spawnSync } from 'node:child_process';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

// Execute the production AX traversal/cursor arithmetic with synthetic metadata.
// No native AX, application, keyboard, personal config or network is accessed.
function fn(source, name) {
  const start = source.indexOf(`    fn ${name}(`);
  assert.ok(start >= 0, name);
  const end = source.indexOf('\n    }', start);
  assert.ok(end > start, name);
  return source.slice(start, end + 6);
}
// 模組頂層（無縮排）的函式。
function topFn(source, name) {
  const start = source.search(new RegExp(`^(pub(\\(crate\\))? )?fn ${name}\\(`, 'm'));
  assert.ok(start >= 0, name);
  const end = source.indexOf('\n}', start);
  assert.ok(end > start, name);
  return source.slice(start, end + 2);
}

test('CTX-01 and CTX-03: UTF-16 cursor bounds and secure AX subtrees', async () => {
  const source = await readFile(new URL('../src-tauri/src/context.rs', import.meta.url), 'utf8');
  const textproc = await readFile(new URL('../src-tauri/src/textproc.rs', import.meta.url), 'utf8');
  // 擷取路徑必須把 AX 的 UTF-16 位置交給下面測的 cursor_before／text_around_cursor。
  assert.match(source, /attr_range\(&elements\.focused, "AXSelectedTextRange"\)\s*\.map\(\|\(pos, _\)\| pos\)/);
  assert.ok(source.includes('cursor_before = super::cursor_before(&value, pos);'));
  assert.ok(source.includes('super::text_around_cursor(&value, around_pos)'));
  const dir = await mkdtemp(join(tmpdir(), 'shuotype-context-privacy-'));
  try {
    const harness = `#![allow(dead_code, non_snake_case, unused_unsafe)]
use std::collections::VecDeque;
use std::sync::Mutex;
const CTX_MAX_NODES: usize = 800;
const CTX_VISIBLE_CHARS: usize = 3000;
const CTX_CURSOR_CHARS: usize = 500;
#[derive(Clone)] struct Owned(usize);
#[derive(Clone)] struct Node {role: Option<&'static str>, secure: bool, text: Option<&'static str>, children: Vec<usize>}
static TREE: Mutex<Vec<Node>> = Mutex::new(Vec::new());
static READS: Mutex<Vec<usize>> = Mutex::new(Vec::new());
static CHILD_READS: Mutex<Vec<usize>> = Mutex::new(Vec::new());
static RANGE: Mutex<(usize, usize)> = Mutex::new((0, 0));
fn CFRetain(id: usize) -> usize { id }
fn set_paste_target_timeout(_: &Owned) {}
fn attr_string_before(el: &Owned, _: &str, _: std::time::Instant) -> Option<String> {TREE.lock().unwrap()[el.0].role.map(str::to_string)}
fn secure_or_unknown(el: &Owned, _: std::time::Instant) -> bool {TREE.lock().unwrap()[el.0].secure}
fn attr_string_capped(el: &Owned, _: &str, _: usize) -> Option<String> {READS.lock().unwrap().push(el.0); TREE.lock().unwrap()[el.0].text.map(str::to_string)}
fn attr_children(el: &Owned) -> Vec<Owned> {CHILD_READS.lock().unwrap().push(el.0); TREE.lock().unwrap()[el.0].children.iter().map(|i| Owned(*i)).collect()}
fn truncate_chars(s: &str, n: usize) -> String {s.chars().take(n).collect()}
mod textproc { ${topFn(textproc, 'utf16_byte')} }
${topFn(source, 'last_chars')}
${topFn(source, 'cursor_before')}
fn captured_cursor_before(value: &str, pos: usize) -> String { cursor_before(value, pos) }
${source.slice(source.indexOf('fn typing_focus_editable('), source.indexOf('#[cfg(not(target_os = \"macos\"))]', source.indexOf('fn typing_focus_editable(')))}
${fn(source, 'collect_visible_text')}
${topFn(source, 'text_around_cursor')}
#[test] fn secure_role_never_counts_as_editable() {assert!(!typing_focus_editable(false, Some("AXSecureTextField"), None, Some(true), Some(true)));}
#[test] fn cursor_before_emoji_never_includes_after_caret() {
    assert_eq!(captured_cursor_before("😀😀😀😀😀SECRET", 10), "😀😀😀😀😀");
    let before = format!("{}{}", "😀".repeat(300), "a".repeat(300));
    assert_eq!(captured_cursor_before(&format!("{before}AFTER_CARET_SENTINEL"), 900), "a".repeat(300));
}
#[test] fn cursor_before_rejects_split_surrogate_and_out_of_bounds() {
    assert_eq!(captured_cursor_before("a😀秘密", 2), "");
    assert_eq!(captured_cursor_before("a😀秘密", 99), "");
    assert_eq!(captured_cursor_before("a😀秘密", 3), "a😀");
    assert_eq!(captured_cursor_before("a😀秘密", 0), "");
}
#[test] fn around_cursor_uses_utf16_selection_start() {
    let value = format!("{}{}", "😀".repeat(600), "x".repeat(600));
    assert_eq!(text_around_cursor(&value, Some(1200)), format!("{}{}", "😀".repeat(500), "x".repeat(500)));
    assert_eq!(text_around_cursor(&value, Some(1)), "");
}
fn bfs_case(role: Option<&'static str>, secure: bool, blocked: bool) {
    *TREE.lock().unwrap() = vec![Node {role:Some("AXWindow"),secure:false,text:None,children:vec![1]}, Node {role,secure,text:Some("PARENT_TEXT"),children:vec![2]}, Node {role:Some("AXStaticText"),secure:false,text:Some("CHILD_TEXT"),children:vec![]}];
    READS.lock().unwrap().clear(); CHILD_READS.lock().unwrap().clear();
    let output = collect_visible_text(&Owned(0), std::time::Instant::now() + std::time::Duration::from_secs(1));
    if blocked {
        assert_eq!(output, "");
        assert!(READS.lock().unwrap().is_empty());
        assert_eq!(*CHILD_READS.lock().unwrap(), vec![0]);
    } else { assert_eq!(output, "CHILD_TEXT"); }
}
#[test] fn bfs_secure_role_blocks_text_and_children() {bfs_case(Some("AXSecureTextField"), false, true);}
#[test] fn bfs_unknown_role_blocks_text_and_children() {bfs_case(None, true, true);}
#[test] fn bfs_secure_container_subrole_blocks_text_and_children() {bfs_case(Some("AXGroup"), true, true);}
#[test] fn bfs_normal_container_preserves_children() {bfs_case(Some("AXGroup"), false, false);}
`;
    await writeFile(join(dir, 'privacy.rs'), harness);
    execFileSync('rustc', ['--edition=2021', '--test', join(dir, 'privacy.rs'), '-o', join(dir, 'privacy')]);
    const run = spawnSync(join(dir, 'privacy'), ['--test-threads=1'], { encoding: 'utf8' });
    assert.equal(run.status, 0, run.stdout + run.stderr);
  } finally { await rm(dir, { recursive: true, force: true }); }
});

test('CTX-04: typing hint counts per frontmost App and checks AX focus before cooldown persistence', async () => {
  const source = await readFile(new URL('../src-tauri/src/typing_hint_monitor.rs', import.meta.url), 'utf8');
  const start = source.indexOf('fn stopped(');
  const end = source.indexOf('\n#[cfg(target_os = "macos")]\nfn run_tap', start);
  assert.ok(start >= 0 && end > start);
  const policyPath = new URL('../src-tauri/src/typing_hint.rs', import.meta.url).pathname;
  const hotkeySource = await readFile(new URL('../src-tauri/src/hotkey.rs', import.meta.url), 'utf8');
  const dir = await mkdtemp(join(tmpdir(), 'shuotype-typing-privacy-'));
  try {
    // Cases: 0 secure field at the threshold, 1 App switch on the triggering key,
    // 2 frontmost App becomes sensitive, 3 a card is pending, 4 positive control.
    const harness = `#![allow(dead_code)]
use std::sync::{Arc, Mutex, atomic::{AtomicBool, AtomicUsize, Ordering}};
static SHUTTING_DOWN: AtomicBool = AtomicBool::new(false);
static STEP: AtomicUsize = AtomicUsize::new(0);
static CASE: AtomicUsize = AtomicUsize::new(0);
static AX_READS: AtomicUsize = AtomicUsize::new(0);
static SAVED: AtomicUsize = AtomicUsize::new(0);
static HINTS: AtomicUsize = AtomicUsize::new(0);
#[path = ${JSON.stringify(policyPath)}] mod typing_hint;
mod state_machine { #[derive(PartialEq)] pub enum State {Idle} pub struct Machine; impl Machine {pub fn state(&self)->State{State::Idle} pub fn session(&self)->u64{1}} }
mod pipeline {
    pub struct Core {pub sm: std::sync::Mutex<crate::state_machine::Machine>, pub overlay: Overlay, pub card: std::sync::Mutex<Option<(u64, ())>>}
    pub struct Overlay; impl Overlay {pub fn hint(&self, _: &str) {crate::HINTS.fetch_add(1, crate::Ordering::SeqCst);}}
}
mod context {
    pub struct TypingFocus {pub pid: Option<i32>, pub editable: bool}
    fn step() -> usize {crate::STEP.load(crate::Ordering::SeqCst)}
    fn case() -> usize {crate::CASE.load(crate::Ordering::SeqCst)}
    pub fn typing_focus_app() -> TypingFocus {
        match case() {
            1 if step() >= 61 => TypingFocus {pid: Some(2), editable: true},
            2 if step() >= 61 => TypingFocus {pid: Some(3), editable: false},
            _ => TypingFocus {pid: Some(1), editable: true},
        }
    }
    pub fn typing_focus() -> TypingFocus {
        crate::AX_READS.fetch_add(1, crate::Ordering::SeqCst);
        match case() {
            0 if step() >= 61 => TypingFocus {pid: Some(1), editable: false},
            _ => typing_focus_app(),
        }
    }
}
mod settings {
    pub struct Settings;
    impl Settings {pub fn load()->Self{Self} pub fn typing_hint_enabled(&self)->bool{true} pub fn typing_hint_last_attempt(&self)->Option<u64>{None} pub fn typing_hint_hotkey(&self)->&str{"Opt+C"}}
    pub fn config_path()->std::path::PathBuf{std::path::PathBuf::new()}
    pub fn update_config_key(_: &std::path::Path, _: &str, _: u64)->Result<(), ()>{crate::SAVED.fetch_add(1,crate::Ordering::SeqCst); Ok(())}
}
mod typing_hint_keys {pub fn hotkey_text(s: &str)->String{s.into()}}
mod hotkey { ${topFn(hotkeySource, 'unix_now')} }
macro_rules! info {($($t:tt)*)=>{()}}
mod tracing {pub(crate) use info;}
mod crossbeam_channel {
    pub struct Sender<T>(std::marker::PhantomData<T>); pub struct Receiver;
    pub enum RecvTimeoutError {Timeout,Disconnected}
    pub fn bounded<T>(_: usize)->(Sender<T>,Receiver){(Sender(std::marker::PhantomData),Receiver)}
    impl Receiver {pub fn recv_timeout(&self, _: std::time::Duration)->Result<(std::time::Instant,u64),RecvTimeoutError>{
        let step = crate::STEP.fetch_add(1,crate::Ordering::SeqCst) + 1;
        if step > 61 {Err(RecvTimeoutError::Disconnected)} else {Ok((std::time::Instant::now(),1))}
    }}
}
fn run_tap(_: std::sync::Weak<pipeline::Core>, _: crossbeam_channel::Sender<(std::time::Instant,u64)>, _: Arc<AtomicBool>) {}
${source.slice(start, end)}
fn check(case: usize) -> (usize, usize, usize) {
    CASE.store(case, Ordering::SeqCst); STEP.store(0, Ordering::SeqCst); AX_READS.store(0, Ordering::SeqCst);
    SAVED.store(0, Ordering::SeqCst); HINTS.store(0, Ordering::SeqCst);
    let card = Mutex::new(if case == 3 {Some((1, ()))} else {None});
    let core = Arc::new(pipeline::Core{sm:Mutex::new(state_machine::Machine),overlay:pipeline::Overlay,card});
    run(core,Arc::new(AtomicBool::new(false)));
    (SAVED.load(Ordering::SeqCst), HINTS.load(Ordering::SeqCst), AX_READS.load(Ordering::SeqCst))
}
#[test] fn secure_field_at_threshold_does_not_consume_cooldown(){let (saved,hints,_)=check(0); assert_eq!((saved,hints),(0,0));}
#[test] fn app_switch_triggering_key_does_not_complete_old_app_count(){let (saved,hints,ax)=check(1); assert_eq!((saved,hints,ax),(0,0,0));}
#[test] fn sensitive_frontmost_app_is_not_counted(){let (saved,hints,ax)=check(2); assert_eq!((saved,hints,ax),(0,0,0));}
#[test] fn pending_card_does_not_consume_cooldown(){let (saved,hints,_)=check(3); assert_eq!((saved,hints),(0,0));}
#[test] fn positive_control_shows_once_with_two_ax_reads(){let (saved,hints,ax)=check(4); assert_eq!((saved,hints,ax),(1,1,2));}
`;
    await writeFile(join(dir, 'typing.rs'), harness);
    execFileSync('rustc', ['--edition=2021', '--test', join(dir, 'typing.rs'), '-o', join(dir, 'typing')]);
    const run = spawnSync(join(dir, 'typing'), ['--test-threads=1'], { encoding: 'utf8' });
    assert.equal(run.status, 0, run.stdout + run.stderr);
  } finally { await rm(dir, { recursive: true, force: true }); }
});
