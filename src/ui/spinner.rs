//! A braille spinner that animates only on a terminal (no output when piped).

use super::style::{PRIMARY_STYLE, TEXT_STYLE};
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

const FRAMES: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

pub struct Spinner {
    message: Arc<Mutex<String>>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
    running: bool,
}

impl Spinner {
    pub fn new(message: &str) -> Self {
        Spinner {
            message: Arc::new(Mutex::new(message.to_string())),
            stop: Arc::new(AtomicBool::new(false)),
            handle: None,
            running: false,
        }
    }

    pub fn start(&mut self) {
        if self.running {
            return;
        }
        self.running = true;
        if !super::is_terminal() {
            return;
        }
        let message = Arc::clone(&self.message);
        let stop = Arc::clone(&self.stop);
        self.handle = Some(std::thread::spawn(move || {
            let mut frame = 0;
            while !stop.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(80));
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                let msg = message.lock().map(|m| m.clone()).unwrap_or_default();
                print!(
                    "\r\x1b[K{} {}",
                    PRIMARY_STYLE.render(FRAMES[frame]),
                    TEXT_STYLE.render(&msg)
                );
                let _ = std::io::stdout().flush();
                frame = (frame + 1) % FRAMES.len();
            }
        }));
    }

    pub fn stop(&mut self) {
        if !self.running {
            return;
        }
        self.running = false;
        if let Some(h) = self.handle.take() {
            self.stop.store(true, Ordering::SeqCst);
            let _ = h.join();
            print!("\r\x1b[K");
            let _ = std::io::stdout().flush();
        }
    }

    pub fn update_message(&self, message: &str) {
        if let Ok(mut m) = self.message.lock() {
            *m = message.to_string();
        }
    }

    pub fn stop_with_message(&mut self, message: &str) {
        self.stop();
        println!("{message}");
    }

    pub fn stop_with_success(&mut self, message: &str) {
        self.stop();
        super::show_success(message);
    }

    pub fn stop_with_error(&mut self, message: &str) {
        self.stop();
        super::show_error(message);
    }
}

impl Drop for Spinner {
    fn drop(&mut self) {
        self.stop();
    }
}
