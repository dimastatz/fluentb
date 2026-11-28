//! The rewrite engine in use: the local llama.cpp model, or an installed CLI the user
//! opted in to.

use super::cli_rewriter::CliRewriter;
use super::rewriter::Rewriter;
use crate::config::{Rewrite, RewriteEngine, Style};
use crate::facade::Result;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

pub enum Engine {
    Local(Rewriter),
    Cli(CliRewriter),
}

impl Engine {
    /// The engine for `engine`. Replacing a local engine drops its loaded model, which
    /// frees its memory.
    pub fn new(engine: &RewriteEngine, config: &Rewrite) -> Self {
        match engine {
            RewriteEngine::Local(model) => Self::Local(Rewriter::new(*model, config)),
            RewriteEngine::Cli(model) => Self::Cli(CliRewriter::new(model.clone(), config)),
        }
    }

    pub fn set_style(&mut self, style: Style) {
        match self {
            Self::Local(rewriter) => rewriter.set_style(style),
            Self::Cli(rewriter) => rewriter.set_style(style),
        }
    }

    pub fn rewrite(&mut self, text: &str, cancel: &AtomicBool) -> Result<String> {
        match self {
            Self::Local(rewriter) => rewriter.rewrite(text, cancel),
            Self::Cli(rewriter) => rewriter.rewrite(text, cancel),
        }
    }

    /// How long until an idle local model should be unloaded; a CLI holds nothing.
    pub fn time_until_unload(&self) -> Option<Duration> {
        match self {
            Self::Local(rewriter) => rewriter.time_until_unload(),
            Self::Cli(_) => None,
        }
    }

    pub fn unload_if_idle(&mut self) {
        if let Self::Local(rewriter) = self {
            rewriter.unload_if_idle();
        }
    }
}
