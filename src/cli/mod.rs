//! A command-line layer with the observable behaviour of spf13/cobra v1.8 and
//! spf13/pflag as the Go ghox uses them: command lookup, flag parsing, help and
//! usage text, error texts, suggestions, the `help` and `completion` commands
//! and the hidden `__complete` protocol used by the shell scripts.

pub mod goparse;

use std::rc::Rc;

/// Runs a command: (cli, this command's id, positional args).
pub type Action = Rc<dyn Fn(&mut Cli, usize, &[String]) -> Result<(), String>>;
/// Completes positional args: (cli, command id, args, to_complete) -> (completions, directive).
pub type ValidArgsFn = Rc<dyn Fn(&mut Cli, usize, &[String], &str) -> (Vec<String>, u32)>;

pub const DIRECTIVE_ERROR: u32 = 1;
pub const DIRECTIVE_NO_SPACE: u32 = 2;
pub const DIRECTIVE_NO_FILE_COMP: u32 = 4;
pub const DIRECTIVE_FILTER_FILE_EXT: u32 = 8;
pub const DIRECTIVE_FILTER_DIRS: u32 = 16;
pub const DIRECTIVE_KEEP_ORDER: u32 = 32;
const DIRECTIVE_MAX: u32 = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlagKind {
    Bool,
    Str,
    Int,
}

#[derive(Clone, Debug)]
pub struct Flag {
    pub name: String,
    pub shorthand: Option<u8>,
    pub kind: FlagKind,
    /// pflag's DefValue.
    pub default: String,
    pub usage: String,
    pub value: String,
    pub changed: bool,
    pub by_cobra: bool,
}

impl Flag {
    fn no_opt_def_val(&self) -> &str {
        if self.kind == FlagKind::Bool {
            "true"
        } else {
            ""
        }
    }

    /// "-n, --depth" or "--changelog", as pflag names flags in errors.
    fn display_name(&self) -> String {
        match self.shorthand {
            Some(s) => format!("-{}, --{}", s as char, self.name),
            None => format!("--{}", self.name),
        }
    }

    fn type_name(&self) -> &'static str {
        match self.kind {
            FlagKind::Bool => "bool",
            FlagKind::Str => "string",
            FlagKind::Int => "int",
        }
    }

    fn default_is_zero(&self) -> bool {
        match self.kind {
            FlagKind::Bool => self.default == "false",
            FlagKind::Str => self.default.is_empty(),
            FlagKind::Int => self.default == "0",
        }
    }

    fn set(&mut self, value: &str) -> Result<(), String> {
        let parsed = match self.kind {
            FlagKind::Bool => goparse::parse_bool(value).map(|b| b.to_string()),
            FlagKind::Int => goparse::parse_int(value).map(|i| i.to_string()),
            FlagKind::Str => Ok(value.to_string()),
        };
        match parsed {
            Ok(v) => {
                self.value = v;
                self.changed = true;
                Ok(())
            }
            Err(e) => Err(format!(
                "invalid argument {} for {} flag: {e}",
                crate::gojson::go_quote(value),
                crate::gojson::go_quote(&self.display_name())
            )),
        }
    }
}

/// Positional argument validation (cobra's `Args`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Args {
    /// `Args: nil`: legacy checking during lookup, then anything goes.
    Legacy,
    None,
    Exact(usize),
    Max(usize),
    Min(usize),
}

/// A command definition, turned into the arena by [`Cli::new`].
#[derive(Clone)]
pub struct Cmd {
    use_: String,
    short: String,
    long: String,
    example: String,
    args: Args,
    run: Option<Action>,
    valid_args_fn: Option<ValidArgsFn>,
    hidden: bool,
    aliases: Vec<String>,
    disable_flags_in_use_line: bool,
    disable_flag_parsing: bool,
    flags: Vec<Flag>,
    subs: Vec<Cmd>,
    version: String,
}

impl Cmd {
    pub fn new(use_: &str) -> Self {
        Cmd {
            use_: use_.into(),
            short: String::new(),
            long: String::new(),
            example: String::new(),
            args: Args::Legacy,
            run: None,
            valid_args_fn: None,
            hidden: false,
            aliases: Vec::new(),
            disable_flags_in_use_line: false,
            disable_flag_parsing: false,
            flags: Vec::new(),
            subs: Vec::new(),
            version: String::new(),
        }
    }
    pub fn short(mut self, s: &str) -> Self {
        self.short = s.into();
        self
    }
    pub fn long(mut self, s: &str) -> Self {
        self.long = s.into();
        self
    }
    pub fn example(mut self, s: &str) -> Self {
        self.example = s.into();
        self
    }
    pub fn args(mut self, a: Args) -> Self {
        self.args = a;
        self
    }
    pub fn version(mut self, v: &str) -> Self {
        self.version = v.into();
        self
    }
    pub fn hidden(mut self) -> Self {
        self.hidden = true;
        self
    }
    pub fn alias(mut self, a: &str) -> Self {
        self.aliases.push(a.into());
        self
    }
    pub fn disable_flags_in_use_line(mut self) -> Self {
        self.disable_flags_in_use_line = true;
        self
    }
    pub fn disable_flag_parsing(mut self) -> Self {
        self.disable_flag_parsing = true;
        self
    }
    pub fn valid_args_fn(mut self, f: ValidArgsFn) -> Self {
        self.valid_args_fn = Some(f);
        self
    }
    /// A Run that does not need the CLI: (flags view, args).
    pub fn run(mut self, f: impl Fn(&Invocation) + 'static) -> Self {
        self.run = Some(Rc::new(move |cli: &mut Cli, id: usize, args: &[String]| {
            f(&Invocation {
                cli,
                id,
                args: args.to_vec(),
            });
            Ok(())
        }));
        self
    }
    pub fn action(mut self, a: Action) -> Self {
        self.run = Some(a);
        self
    }
    fn flag(mut self, name: &str, short: &str, kind: FlagKind, default: &str, usage: &str) -> Self {
        self.flags.push(Flag {
            name: name.into(),
            shorthand: short.bytes().next(),
            kind,
            default: default.into(),
            usage: usage.into(),
            value: default.into(),
            changed: false,
            by_cobra: false,
        });
        self
    }
    pub fn bool_flag(self, name: &str, short: &str, usage: &str) -> Self {
        self.flag(name, short, FlagKind::Bool, "false", usage)
    }
    pub fn string_flag(self, name: &str, short: &str, default: &str, usage: &str) -> Self {
        self.flag(name, short, FlagKind::Str, default, usage)
    }
    pub fn int_flag(self, name: &str, short: &str, default: i64, usage: &str) -> Self {
        self.flag(name, short, FlagKind::Int, &default.to_string(), usage)
    }
    #[allow(clippy::should_implement_trait)]
    pub fn sub(mut self, c: Cmd) -> Self {
        self.subs.push(c);
        self
    }
}

/// What a Run sees: parsed flags and positional args.
pub struct Invocation<'a> {
    pub cli: &'a Cli,
    pub id: usize,
    pub args: Vec<String>,
}

impl Invocation<'_> {
    fn flag(&self, name: &str) -> Option<&Flag> {
        self.cli.nodes[self.id]
            .flags
            .iter()
            .find(|f| f.name == name)
    }
    pub fn get_string(&self, name: &str) -> String {
        self.flag(name).map(|f| f.value.clone()).unwrap_or_default()
    }
    pub fn get_bool(&self, name: &str) -> bool {
        self.flag(name).is_some_and(|f| f.value == "true")
    }
    pub fn get_int(&self, name: &str) -> i64 {
        self.flag(name)
            .and_then(|f| f.value.parse().ok())
            .unwrap_or(0)
    }
}

struct Node {
    use_: String,
    short: String,
    long: String,
    example: String,
    args: Args,
    run: Option<Action>,
    valid_args_fn: Option<ValidArgsFn>,
    hidden: bool,
    aliases: Vec<String>,
    disable_flags_in_use_line: bool,
    disable_flag_parsing: bool,
    flags: Vec<Flag>,
    parsed_args: Vec<String>,
    children: Vec<usize>,
    parent: Option<usize>,
    version: String,
    max_name_len: usize,
    called_as: String,
    help_cmd: Option<usize>,
}

enum ExecError {
    Help,
    Msg(String),
}

pub struct Cli {
    nodes: Vec<Node>,
}

const ROOT: usize = 0;

fn trim_trailing(s: &str) -> &str {
    s.trim_end()
}

fn go_slice(v: &[String]) -> String {
    format!("[{}]", v.join(" "))
}

/// Go's `%#q` of a []string: backquoted when possible.
fn hash_q(v: &[String]) -> String {
    let parts: Vec<String> = v
        .iter()
        .map(|s| {
            let can_backquote = !s.contains('`')
                && s.chars()
                    .all(|c| c == '\t' || !(c.is_control() || c == '\u{FEFF}'));
            if can_backquote {
                format!("`{s}`")
            } else {
                crate::gojson::go_quote(s)
            }
        })
        .collect();
    format!("[{}]", parts.join(" "))
}

impl Cli {
    pub fn new(root: Cmd) -> Self {
        let mut cli = Cli { nodes: Vec::new() };
        cli.insert(root, None);
        cli
    }

    fn insert(&mut self, c: Cmd, parent: Option<usize>) -> usize {
        let id = self.nodes.len();
        self.nodes.push(Node {
            use_: c.use_,
            short: c.short,
            long: c.long,
            example: c.example,
            args: c.args,
            run: c.run,
            valid_args_fn: c.valid_args_fn,
            hidden: c.hidden,
            aliases: c.aliases,
            disable_flags_in_use_line: c.disable_flags_in_use_line,
            disable_flag_parsing: c.disable_flag_parsing,
            flags: c.flags,
            parsed_args: Vec::new(),
            children: Vec::new(),
            parent,
            version: c.version,
            max_name_len: 0,
            called_as: String::new(),
            help_cmd: None,
        });
        if let Some(p) = parent {
            self.add_child(p, id);
        }
        for s in c.subs {
            self.insert(s, Some(id));
        }
        id
    }

    fn add_child(&mut self, parent: usize, child: usize) {
        self.nodes[child].parent = Some(parent);
        self.nodes[parent].children.push(child);
        let len = self.name(child).len();
        if len > self.nodes[parent].max_name_len {
            self.nodes[parent].max_name_len = len;
        }
    }

    fn remove_child(&mut self, parent: usize, child: usize) {
        self.nodes[parent].children.retain(|&c| c != child);
        let max = self.nodes[parent]
            .children
            .iter()
            .map(|&c| self.name(c).len())
            .max()
            .unwrap_or(0);
        self.nodes[parent].max_name_len = max;
    }

    pub fn name(&self, n: usize) -> String {
        self.nodes[n]
            .use_
            .split(' ')
            .next()
            .unwrap_or("")
            .to_string()
    }

    pub fn command_path(&self, n: usize) -> String {
        match self.nodes[n].parent {
            Some(p) => format!("{} {}", self.command_path(p), self.name(n)),
            None => self.name(n),
        }
    }

    fn runnable(&self, n: usize) -> bool {
        self.nodes[n].run.is_some()
    }

    fn has_subcommands(&self, n: usize) -> bool {
        !self.nodes[n].children.is_empty()
    }

    fn is_available(&self, n: usize) -> bool {
        if self.nodes[n].hidden {
            return false;
        }
        if let Some(p) = self.nodes[n].parent {
            if self.nodes[p].help_cmd == Some(n) {
                return false;
            }
        }
        self.runnable(n) || self.has_available_subcommands(n)
    }

    fn has_available_subcommands(&self, n: usize) -> bool {
        self.nodes[n].children.iter().any(|&c| self.is_available(c))
    }

    fn is_additional_help_topic(&self, n: usize) -> bool {
        if self.runnable(n) || self.nodes[n].hidden {
            return false;
        }
        self.nodes[n]
            .children
            .iter()
            .all(|&c| self.is_additional_help_topic(c))
    }

    fn sorted_children(&self, n: usize) -> Vec<usize> {
        let mut c = self.nodes[n].children.clone();
        c.sort_by_key(|&x| self.name(x));
        c
    }

    fn name_padding(&self, n: usize) -> usize {
        match self.nodes[n].parent {
            Some(p) if self.nodes[p].max_name_len > 11 => self.nodes[p].max_name_len,
            _ => 11,
        }
    }

    fn lookup(&self, n: usize, name: &str) -> Option<usize> {
        self.nodes[n].flags.iter().position(|f| f.name == name)
    }

    fn lookup_short(&self, n: usize, c: u8) -> Option<usize> {
        self.nodes[n]
            .flags
            .iter()
            .position(|f| f.shorthand == Some(c))
    }

    fn has_no_opt_def_val(&self, name: &str, n: usize) -> bool {
        self.lookup(n, name)
            .is_some_and(|i| !self.nodes[n].flags[i].no_opt_def_val().is_empty())
    }

    fn short_has_no_opt_def_val(&self, name: &str, n: usize) -> bool {
        match name.bytes().next() {
            Some(c) => self
                .lookup_short(n, c)
                .is_some_and(|i| !self.nodes[n].flags[i].no_opt_def_val().is_empty()),
            None => false,
        }
    }

    fn strip_flags(&self, args: &[String], n: usize) -> Vec<String> {
        let mut commands = Vec::new();
        let mut i = 0;
        while i < args.len() {
            let s = &args[i];
            i += 1;
            if s == "--" {
                break;
            }
            let long_takes_value =
                s.starts_with("--") && !s.contains('=') && !self.has_no_opt_def_val(&s[2..], n);
            let short_takes_value = s.starts_with('-')
                && !s.contains('=')
                && s.len() == 2
                && !self.short_has_no_opt_def_val(&s[1..], n);
            if long_takes_value || short_takes_value {
                if args.len() - i <= 1 {
                    break;
                }
                i += 1;
                continue;
            }
            if !s.is_empty() && !s.starts_with('-') {
                commands.push(s.clone());
            }
        }
        commands
    }

    fn args_minus_first_x(&self, args: &[String], x: &str, n: usize) -> Vec<String> {
        let mut pos = 0;
        while pos < args.len() {
            let s = &args[pos];
            if s == "--" {
                break;
            }
            let long_takes_value =
                s.starts_with("--") && !s.contains('=') && !self.has_no_opt_def_val(&s[2..], n);
            let short_takes_value = s.starts_with('-')
                && !s.contains('=')
                && s.len() == 2
                && !self.short_has_no_opt_def_val(&s[1..], n);
            if long_takes_value || short_takes_value {
                pos += 2;
                continue;
            }
            if !s.starts_with('-') && s == x {
                let mut ret = args[..pos].to_vec();
                ret.extend_from_slice(&args[pos + 1..]);
                return ret;
            }
            pos += 1;
        }
        args.to_vec()
    }

    fn find_next(&mut self, n: usize, next: &str) -> Option<usize> {
        let children = self.nodes[n].children.clone();
        for c in children {
            if self.name(c) == next || self.nodes[c].aliases.iter().any(|a| a == next) {
                self.nodes[c].called_as = next.to_string();
                return Some(c);
            }
        }
        None
    }

    fn ld(s: &str, t: &str) -> usize {
        let (s, t) = (s.to_lowercase().into_bytes(), t.to_lowercase().into_bytes());
        let mut d = vec![vec![0usize; t.len() + 1]; s.len() + 1];
        for (i, row) in d.iter_mut().enumerate() {
            row[0] = i;
        }
        for (j, cell) in d[0].iter_mut().enumerate() {
            *cell = j;
        }
        for j in 1..=t.len() {
            for i in 1..=s.len() {
                d[i][j] = if s[i - 1] == t[j - 1] {
                    d[i - 1][j - 1]
                } else {
                    d[i - 1][j].min(d[i][j - 1]).min(d[i - 1][j - 1]) + 1
                };
            }
        }
        d[s.len()][t.len()]
    }

    fn suggestions_for(&self, n: usize, typed: &str) -> Vec<String> {
        let mut out = Vec::new();
        for &c in &self.nodes[n].children {
            if self.is_available(c) {
                let name = self.name(c);
                if Self::ld(typed, &name) <= 2
                    || name.to_lowercase().starts_with(&typed.to_lowercase())
                {
                    out.push(name);
                }
            }
        }
        out
    }

    fn find_suggestions(&self, n: usize, arg: &str) -> String {
        let s = self.suggestions_for(n, arg);
        if s.is_empty() {
            return String::new();
        }
        let mut out = String::from("\n\nDid you mean this?\n");
        for x in s {
            out.push_str(&format!("\t{x}\n"));
        }
        out
    }

    fn legacy_args(&self, n: usize, args: &[String]) -> Result<(), String> {
        if !self.has_subcommands(n) {
            return Ok(());
        }
        if self.nodes[n].parent.is_none() && !args.is_empty() {
            return Err(format!(
                "unknown command {} for {}{}",
                crate::gojson::go_quote(&args[0]),
                crate::gojson::go_quote(&self.command_path(n)),
                self.find_suggestions(n, &args[0])
            ));
        }
        Ok(())
    }

    /// cobra's `Find`: the command named by `args` and the args left for it.
    pub fn find(
        &mut self,
        start: usize,
        args: &[String],
    ) -> (usize, Vec<String>, Result<(), String>) {
        let mut c = start;
        let mut inner = args.to_vec();
        loop {
            let stripped = self.strip_flags(&inner, c);
            let Some(next) = stripped.first().cloned() else {
                break;
            };
            match self.find_next(c, &next) {
                Some(sub) => {
                    inner = self.args_minus_first_x(&inner, &next, c);
                    c = sub;
                }
                None => break,
            }
        }
        if self.nodes[c].args == Args::Legacy {
            let stripped = self.strip_flags(&inner, c);
            let r = self.legacy_args(c, &stripped);
            return (c, inner, r);
        }
        (c, inner, Ok(()))
    }

    fn validate_args(&self, n: usize, args: &[String]) -> Result<(), String> {
        match self.nodes[n].args {
            Args::Legacy => Ok(()),
            Args::None if !args.is_empty() => Err(format!(
                "unknown command {} for {}",
                crate::gojson::go_quote(&args[0]),
                crate::gojson::go_quote(&self.command_path(n))
            )),
            Args::Exact(k) if args.len() != k => {
                Err(format!("accepts {k} arg(s), received {}", args.len()))
            }
            Args::Max(k) if args.len() > k => Err(format!(
                "accepts at most {k} arg(s), received {}",
                args.len()
            )),
            Args::Min(k) if args.len() < k => Err(format!(
                "requires at least {k} arg(s), only received {}",
                args.len()
            )),
            _ => Ok(()),
        }
    }

    pub fn init_help_flag(&mut self, n: usize) {
        if self.lookup(n, "help").is_none() {
            let name = self.name(n);
            let usage = if name.is_empty() {
                "help for this command".into()
            } else {
                format!("help for {name}")
            };
            self.nodes[n].flags.push(Flag {
                name: "help".into(),
                shorthand: Some(b'h'),
                kind: FlagKind::Bool,
                default: "false".into(),
                usage,
                value: "false".into(),
                changed: false,
                by_cobra: true,
            });
        }
    }

    pub fn init_version_flag(&mut self, n: usize) {
        if self.nodes[n].version.is_empty() || self.lookup(n, "version").is_some() {
            return;
        }
        let name = self.name(n);
        let usage = if name.is_empty() {
            "version for this command".into()
        } else {
            format!("version for {name}")
        };
        let shorthand = if self.lookup_short(n, b'v').is_none() {
            Some(b'v')
        } else {
            None
        };
        self.nodes[n].flags.push(Flag {
            name: "version".into(),
            shorthand,
            kind: FlagKind::Bool,
            default: "false".into(),
            usage,
            value: "false".into(),
            changed: false,
            by_cobra: true,
        });
    }

    /// pflag's `FlagSet.Parse` (interspersed, ContinueOnError).
    fn parse_flags(&mut self, n: usize, arguments: &[String]) -> Result<(), String> {
        if self.nodes[n].disable_flag_parsing {
            return Ok(());
        }
        self.nodes[n].parsed_args.clear();
        let mut args: Vec<String> = arguments.to_vec();
        args.reverse(); // pop from the end
        while let Some(s) = args.pop() {
            if s.is_empty() || !s.starts_with('-') || s.len() == 1 {
                self.nodes[n].parsed_args.push(s);
                continue;
            }
            if s.as_bytes()[1] == b'-' {
                if s.len() == 2 {
                    while let Some(rest) = args.pop() {
                        self.nodes[n].parsed_args.push(rest);
                    }
                    break;
                }
                self.parse_long(n, &s, &mut args)?;
            } else {
                self.parse_short(n, &s, &mut args)?;
            }
        }
        Ok(())
    }

    fn parse_long(&mut self, n: usize, s: &str, args: &mut Vec<String>) -> Result<(), String> {
        let name = &s[2..];
        if name.is_empty() || name.starts_with('-') || name.starts_with('=') {
            return Err(format!("bad flag syntax: {s}"));
        }
        let (name, inline) = match name.split_once('=') {
            Some((a, b)) => (a, Some(b)),
            None => (name, None),
        };
        let Some(i) = self.lookup(n, name) else {
            return Err(format!("unknown flag: --{name}"));
        };
        let nodef = self.nodes[n].flags[i].no_opt_def_val().to_string();
        let value = if let Some(v) = inline {
            v.to_string()
        } else if !nodef.is_empty() {
            nodef
        } else if let Some(v) = args.pop() {
            v
        } else {
            return Err(format!("flag needs an argument: {s}"));
        };
        self.nodes[n].flags[i].set(&value)
    }

    fn parse_short(&mut self, n: usize, s: &str, args: &mut Vec<String>) -> Result<(), String> {
        let original = args.clone();
        let mut shorthands: &[u8] = &s.as_bytes()[1..];
        while !shorthands.is_empty() {
            // pflag passes the original args to every letter of a cluster
            let mut local = original.clone();
            let c = shorthands[0];
            let mut out = &shorthands[1..];
            let Some(i) = self.lookup_short(n, c) else {
                return Err(format!(
                    "unknown shorthand flag: {} in -{}",
                    goparse::quote_byte(c),
                    String::from_utf8_lossy(shorthands)
                ));
            };
            let nodef = self.nodes[n].flags[i].no_opt_def_val().to_string();
            let value = if shorthands.len() > 2 && shorthands[1] == b'=' {
                out = &[];
                String::from_utf8_lossy(&shorthands[2..]).into_owned()
            } else if !nodef.is_empty() {
                nodef
            } else if shorthands.len() > 1 {
                out = &[];
                String::from_utf8_lossy(&shorthands[1..]).into_owned()
            } else if let Some(v) = local.pop() {
                v
            } else {
                return Err(format!(
                    "flag needs an argument: {} in -{}",
                    goparse::quote_byte(c),
                    String::from_utf8_lossy(shorthands)
                ));
            };
            self.nodes[n].flags[i].set(&value)?;
            *args = local;
            shorthands = out;
        }
        Ok(())
    }

    fn flag_value(&self, n: usize, name: &str) -> Option<&Flag> {
        self.lookup(n, name).map(|i| &self.nodes[n].flags[i])
    }

    // ---- help & usage -------------------------------------------------------------

    fn has_available_flags(&self, n: usize) -> bool {
        !self.nodes[n].flags.is_empty()
    }

    pub fn use_line(&self, n: usize) -> String {
        let mut line = match self.nodes[n].parent {
            Some(p) => format!("{} {}", self.command_path(p), self.nodes[n].use_),
            None => self.nodes[n].use_.clone(),
        };
        if self.nodes[n].disable_flags_in_use_line {
            return line;
        }
        if self.has_available_flags(n) && !line.contains("[flags]") {
            line.push_str(" [flags]");
        }
        line
    }

    /// pflag's `FlagUsages`: sorted, aligned, with defaults.
    pub fn flag_usages(&self, n: usize) -> String {
        let mut flags: Vec<&Flag> = self.nodes[n].flags.iter().collect();
        flags.sort_by(|a, b| a.name.cmp(&b.name));
        let mut lines = Vec::new();
        let mut maxlen = 0;
        for f in flags {
            let mut line = match f.shorthand {
                Some(s) => format!("  -{}, --{}", s as char, f.name),
                None => format!("      --{}", f.name),
            };
            let varname = if f.kind == FlagKind::Bool {
                ""
            } else {
                f.type_name()
            };
            if !varname.is_empty() {
                line.push(' ');
                line.push_str(varname);
            }
            line.push('\0');
            maxlen = maxlen.max(line.len());
            line.push_str(&f.usage);
            if !f.default_is_zero() {
                if f.kind == FlagKind::Str {
                    line.push_str(&format!(
                        " (default {})",
                        crate::gojson::go_quote(&f.default)
                    ));
                } else {
                    line.push_str(&format!(" (default {})", f.default));
                }
            }
            lines.push(line);
        }
        let mut out = String::new();
        for line in lines {
            let sidx = line.find('\0').unwrap_or(0);
            let spacing = " ".repeat(maxlen - sidx);
            out.push_str(&format!(
                "{} {} {}\n",
                &line[..sidx],
                spacing,
                &line[sidx + 1..]
            ));
        }
        out
    }

    pub fn usage_string(&self, n: usize) -> String {
        let node = &self.nodes[n];
        let mut s = String::from("Usage:");
        if self.runnable(n) {
            s.push_str(&format!("\n  {}", self.use_line(n)));
        }
        let subs = self.has_available_subcommands(n);
        if subs {
            s.push_str(&format!("\n  {} [command]", self.command_path(n)));
        }
        if !node.aliases.is_empty() {
            let mut na = vec![self.name(n)];
            na.extend(node.aliases.iter().cloned());
            s.push_str(&format!("\n\nAliases:\n  {}", na.join(", ")));
        }
        if !node.example.is_empty() {
            s.push_str(&format!("\n\nExamples:\n{}", node.example));
        }
        if subs {
            s.push_str("\n\nAvailable Commands:");
            for c in self.sorted_children(n) {
                if self.is_available(c) || self.name(c) == "help" {
                    let name = self.name(c);
                    let pad = self.name_padding(c).saturating_sub(name.chars().count());
                    s.push_str(&format!(
                        "\n  {name}{} {}",
                        " ".repeat(pad),
                        self.nodes[c].short
                    ));
                }
            }
        }
        if self.has_available_flags(n) {
            s.push_str(&format!(
                "\n\nFlags:\n{}",
                trim_trailing(&self.flag_usages(n))
            ));
        }
        let topics: Vec<usize> = self
            .sorted_children(n)
            .into_iter()
            .filter(|&c| self.is_additional_help_topic(c))
            .collect();
        if !topics.is_empty() {
            s.push_str("\n\nAdditional help topics:");
            for c in topics {
                let path = self.command_path(c);
                s.push_str(&format!("\n  {path} {}", self.nodes[c].short));
            }
        }
        if subs {
            s.push_str(&format!(
                "\n\nUse \"{} [command] --help\" for more information about a command.",
                self.command_path(n)
            ));
        }
        s.push('\n');
        s
    }

    pub fn help_string(&self, n: usize) -> String {
        let node = &self.nodes[n];
        let text = if node.long.is_empty() {
            &node.short
        } else {
            &node.long
        };
        let mut s = String::new();
        if !text.is_empty() {
            s.push_str(trim_trailing(text));
            s.push_str("\n\n");
        }
        if self.runnable(n) || self.has_subcommands(n) {
            s.push_str(&self.usage_string(n));
        }
        s
    }

    // ---- execution ----------------------------------------------------------------

    fn execute(&mut self, n: usize, args: &[String]) -> Result<(), ExecError> {
        self.init_help_flag(n);
        self.init_version_flag(n);
        self.parse_flags(n, args).map_err(ExecError::Msg)?;
        if self
            .flag_value(n, "help")
            .is_some_and(|f| f.value == "true")
        {
            return Err(ExecError::Help);
        }
        if !self.nodes[n].version.is_empty()
            && self
                .flag_value(n, "version")
                .is_some_and(|f| f.value == "true")
        {
            println!("ghox v{}", self.nodes[n].version);
            return Ok(());
        }
        if !self.runnable(n) {
            return Err(ExecError::Help);
        }
        let positional = if self.nodes[n].disable_flag_parsing {
            args.to_vec()
        } else {
            self.nodes[n].parsed_args.clone()
        };
        self.validate_args(n, &positional).map_err(ExecError::Msg)?;
        let run = self.nodes[n].run.clone().expect("runnable");
        run(self, n, &positional).map_err(ExecError::Msg)
    }

    /// cobra's `ExecuteC` with SilenceErrors: returns the error for the caller to show.
    pub fn execute_c(&mut self, args: &[String]) -> Result<(), String> {
        self.init_default_help_cmd();
        self.init_default_completion_cmd();
        self.init_complete_cmd(args);
        let (cmd, flags, found) = self.find(ROOT, args);
        found?;
        if self.nodes[cmd].called_as.is_empty() {
            self.nodes[cmd].called_as = self.name(cmd);
        }
        match self.execute(cmd, &flags) {
            Ok(()) => Ok(()),
            Err(ExecError::Help) => {
                print!("{}", self.help_string(cmd));
                Ok(())
            }
            Err(ExecError::Msg(e)) => {
                eprintln!("{}", self.usage_string(cmd));
                Err(e)
            }
        }
    }

    fn init_default_help_cmd(&mut self) {
        if !self.has_subcommands(ROOT) {
            return;
        }
        let id = match self.nodes[ROOT].help_cmd {
            Some(id) => id,
            None => {
                let root_name = self.name(ROOT);
                let help = Cmd::new("help [command]")
                    .short("Help about any command")
                    .long(&format!(
                        "Help provides help for any command in the application.\nSimply type {root_name} help [path to command] for full details."
                    ))
                    .valid_args_fn(Rc::new(|cli: &mut Cli, _n: usize, args: &[String], to_complete: &str| {
                        let (cmd, _, e) = cli.find(ROOT, args);
                        if e.is_err() {
                            return (Vec::new(), DIRECTIVE_NO_FILE_COMP);
                        }
                        let help_cmd = cli.nodes[cmd].help_cmd;
                        let comps = cli
                            .sorted_children(cmd)
                            .into_iter()
                            .filter(|&s| cli.is_available(s) || Some(s) == help_cmd)
                            .filter(|&s| cli.name(s).starts_with(to_complete))
                            .map(|s| format!("{}\t{}", cli.name(s), cli.nodes[s].short))
                            .collect();
                        (comps, DIRECTIVE_NO_FILE_COMP)
                    }))
                    .action(Rc::new(|cli: &mut Cli, _n: usize, args: &[String]| {
                        let (cmd, _, e) = cli.find(ROOT, args);
                        if e.is_err() {
                            eprintln!("Unknown help topic {}", hash_q(args));
                            eprint!("{}", cli.usage_string(ROOT));
                        } else {
                            cli.init_help_flag(cmd);
                            cli.init_version_flag(cmd);
                            print!("{}", cli.help_string(cmd));
                        }
                        Ok(())
                    }));
                let id = self.insert(help, None);
                self.nodes[ROOT].help_cmd = Some(id);
                id
            }
        };
        self.remove_child(ROOT, id);
        self.add_child(ROOT, id);
    }

    fn init_default_completion_cmd(&mut self) {
        if !self.has_subcommands(ROOT)
            || self.nodes[ROOT]
                .children
                .iter()
                .any(|&c| self.name(c) == "completion")
        {
            return;
        }
        let root = self.name(ROOT);
        let no_file: ValidArgsFn = Rc::new(|_: &mut Cli, _: usize, _: &[String], _: &str| {
            (Vec::new(), DIRECTIVE_NO_FILE_COMP)
        });
        let script = |shell: &'static str| -> Action {
            Rc::new(move |cli: &mut Cli, n: usize, _args: &[String]| {
                let no_desc = cli
                    .flag_value(n, "no-descriptions")
                    .is_some_and(|f| f.value == "true");
                print!("{}", completion_script(shell, no_desc));
                Ok(())
            })
        };
        let desc = "disable completion descriptions";
        let completion = Cmd::new("completion")
            .short("Generate the autocompletion script for the specified shell")
            .long(&format!("Generate the autocompletion script for {root} for the specified shell.\nSee each sub-command's help for details on how to use the generated script.\n"))
            .args(Args::None)
            .valid_args_fn(no_file.clone())
            .sub(Cmd::new("bash")
                .short("Generate the autocompletion script for bash")
                .long(&format!("Generate the autocompletion script for the bash shell.\n\nThis script depends on the 'bash-completion' package.\nIf it is not installed already, you can install it via your OS's package manager.\n\nTo load completions in your current shell session:\n\n\tsource <({root} completion bash)\n\nTo load completions for every new session, execute once:\n\n#### Linux:\n\n\t{root} completion bash > /etc/bash_completion.d/{root}\n\n#### macOS:\n\n\t{root} completion bash > $(brew --prefix)/etc/bash_completion.d/{root}\n\nYou will need to start a new shell for this setup to take effect.\n"))
                .args(Args::None)
                .disable_flags_in_use_line()
                .valid_args_fn(no_file.clone())
                .action(script("bash"))
                .bool_flag("no-descriptions", "", desc))
            .sub(Cmd::new("zsh")
                .short("Generate the autocompletion script for zsh")
                .long(&format!("Generate the autocompletion script for the zsh shell.\n\nIf shell completion is not already enabled in your environment you will need\nto enable it.  You can execute the following once:\n\n\techo \"autoload -U compinit; compinit\" >> ~/.zshrc\n\nTo load completions in your current shell session:\n\n\tsource <({root} completion zsh)\n\nTo load completions for every new session, execute once:\n\n#### Linux:\n\n\t{root} completion zsh > \"${{fpath[1]}}/_{root}\"\n\n#### macOS:\n\n\t{root} completion zsh > $(brew --prefix)/share/zsh/site-functions/_{root}\n\nYou will need to start a new shell for this setup to take effect.\n"))
                .args(Args::None)
                .valid_args_fn(no_file.clone())
                .action(script("zsh"))
                .bool_flag("no-descriptions", "", desc))
            .sub(Cmd::new("fish")
                .short("Generate the autocompletion script for fish")
                .long(&format!("Generate the autocompletion script for the fish shell.\n\nTo load completions in your current shell session:\n\n\t{root} completion fish | source\n\nTo load completions for every new session, execute once:\n\n\t{root} completion fish > ~/.config/fish/completions/{root}.fish\n\nYou will need to start a new shell for this setup to take effect.\n"))
                .args(Args::None)
                .valid_args_fn(no_file.clone())
                .action(script("fish"))
                .bool_flag("no-descriptions", "", desc))
            .sub(Cmd::new("powershell")
                .short("Generate the autocompletion script for powershell")
                .long(&format!("Generate the autocompletion script for powershell.\n\nTo load completions in your current shell session:\n\n\t{root} completion powershell | Out-String | Invoke-Expression\n\nTo load completions for every new session, add the output of the above command\nto your powershell profile.\n"))
                .args(Args::None)
                .valid_args_fn(no_file)
                .action(script("powershell"))
                .bool_flag("no-descriptions", "", desc));
        self.insert(completion, Some(ROOT));
    }

    fn init_complete_cmd(&mut self, args: &[String]) {
        let cmd = Cmd::new("__complete [command-line]")
            .alias("__completeNoDesc")
            .disable_flags_in_use_line()
            .hidden()
            .disable_flag_parsing()
            .args(Args::Min(1))
            .short("Request shell completion choices for the specified command-line")
            .long("__complete is a special command that is used by the shell completion logic\nto request completion choices for the specified command-line.")
            .action(Rc::new(|cli: &mut Cli, n: usize, args: &[String]| {
                let (_final, comps, directive, err) = cli.get_completions(n, args);
                if let Some(e) = err {
                    comp_debug(&format!("[Error] {e}\n"), true);
                }
                let no_desc = cli.nodes[n].called_as == "__completeNoDesc";
                let mut out = String::new();
                for comp in comps {
                    let mut c = comp.as_str();
                    if no_desc {
                        c = c.split('\t').next().unwrap_or("");
                    }
                    c = c.split('\n').next().unwrap_or("");
                    out.push_str(c.trim());
                    out.push('\n');
                }
                out.push_str(&format!(":{directive}\n"));
                print!("{out}");
                eprintln!("Completion ended with directive: {}", directive_string(directive));
                Ok(())
            }));
        let id = self.insert(cmd, Some(ROOT));
        let (found, _, err) = self.find(ROOT, args);
        if err.is_err() || self.name(found) != "__complete" {
            self.remove_child(ROOT, id);
        }
    }

    fn check_if_flag_completion(
        &self,
        n: usize,
        args: &[String],
        last_arg: &str,
    ) -> (Option<usize>, Vec<String>, String, Option<String>) {
        if self.nodes[n].disable_flag_parsing {
            return (None, args.to_vec(), last_arg.to_string(), None);
        }
        let mut flag_name = String::new();
        let mut trimmed = args.to_vec();
        let mut with_equal = false;
        let mut last = last_arg.to_string();
        if last_arg.starts_with('-') {
            match last_arg.find('=') {
                Some(idx) => {
                    flag_name = if last_arg[..idx].starts_with("--") {
                        last_arg[2..idx].to_string()
                    } else {
                        String::from_utf8_lossy(&last_arg.as_bytes()[idx - 1..idx]).into_owned()
                    };
                    last = last_arg[idx + 1..].to_string();
                    with_equal = true;
                }
                None => return (None, args.to_vec(), last, None),
            }
        }
        if flag_name.is_empty() {
            if let Some(prev) = args.last() {
                let is_flag_arg = (prev.len() >= 3 && prev.starts_with("--"))
                    || (prev.len() >= 2 && prev.starts_with('-') && !prev[1..].starts_with('-'));
                if is_flag_arg && !prev.contains('=') {
                    flag_name = match prev.strip_prefix("--") {
                        Some(rest) => rest.to_string(),
                        None => {
                            String::from_utf8_lossy(&prev.as_bytes()[prev.len() - 1..]).into_owned()
                        }
                    };
                    trimmed = args[..args.len() - 1].to_vec();
                }
            }
        }
        if flag_name.is_empty() {
            return (None, trimmed, last, None);
        }
        let flag = if flag_name.len() == 1 {
            self.lookup_short(n, flag_name.as_bytes()[0])
        } else {
            self.lookup(n, &flag_name)
        };
        let Some(i) = flag else {
            return (
                None,
                args.to_vec(),
                last_arg.to_string(),
                Some(format!(
                    "Subcommand '{}' does not support flag '{flag_name}'",
                    self.name(n)
                )),
            );
        };
        if !with_equal && !self.nodes[n].flags[i].no_opt_def_val().is_empty() {
            return (None, args.to_vec(), last, None);
        }
        (Some(i), trimmed, last, None)
    }

    fn get_completions(
        &mut self,
        me: usize,
        args: &[String],
    ) -> (usize, Vec<String>, u32, Option<String>) {
        let to_complete = args.last().cloned().unwrap_or_default();
        let trimmed = &args[..args.len().saturating_sub(1)];
        let (fin, final_args, err) = self.find(ROOT, trimmed);
        if err.is_err() {
            return (
                me,
                Vec::new(),
                0,
                Some(format!(
                    "Unable to find a command for arguments: {}",
                    go_slice(trimmed)
                )),
            );
        }
        if !self.nodes[fin].disable_flag_parsing {
            self.init_help_flag(fin);
            self.init_version_flag(fin);
        }
        let (flag, final_args, to_complete, flag_err) =
            self.check_if_flag_completion(fin, &final_args, &to_complete);
        let mut flag_completion = true;
        let mut with_dash = final_args.clone();
        with_dash.push("--".into());
        let _ = self.parse_flags(fin, &with_dash);
        let new_count = self.nodes[fin].parsed_args.len();
        if let Err(e) = self.parse_flags(fin, &final_args) {
            return (
                fin,
                Vec::new(),
                0,
                Some(format!(
                    "Error while parsing flags from args {}: {e}",
                    go_slice(&final_args)
                )),
            );
        }
        let real_count = self.nodes[fin].parsed_args.len();
        if new_count > real_count {
            flag_completion = false;
        }
        if let Some(e) = flag_err {
            if flag_completion {
                return (fin, Vec::new(), 0, Some(e));
            }
        }
        let help_or_version = self.nodes[fin]
            .flags
            .iter()
            .any(|f| f.by_cobra && f.changed && (f.name == "help" || f.name == "version"));
        if help_or_version {
            return (fin, Vec::new(), DIRECTIVE_NO_FILE_COMP, None);
        }
        let final_args = if self.nodes[fin].disable_flag_parsing {
            final_args
        } else {
            self.nodes[fin].parsed_args.clone()
        };
        let mut completions = Vec::new();
        let mut directive;
        if flag.is_none()
            && to_complete.starts_with('-')
            && !to_complete.contains('=')
            && flag_completion
        {
            let mut flags: Vec<&Flag> = self.nodes[fin].flags.iter().collect();
            flags.sort_by(|a, b| a.name.cmp(&b.name));
            for f in flags {
                if !f.changed {
                    let long = format!("--{}", f.name);
                    if long.starts_with(&to_complete) {
                        completions.push(format!("{long}\t{}", f.usage));
                    }
                    if let Some(s) = f.shorthand {
                        let short = format!("-{}", s as char);
                        if short.starts_with(&to_complete) {
                            completions.push(format!("{short}\t{}", f.usage));
                        }
                    }
                }
            }
            directive = DIRECTIVE_NO_FILE_COMP;
            if completions.len() == 1 && completions[0].ends_with('=') {
                directive = DIRECTIVE_NO_SPACE;
            }
            if !self.nodes[fin].disable_flag_parsing {
                return (fin, completions, directive, None);
            }
        } else {
            directive = 0;
            if flag.is_none() {
                let local_changed = self.nodes[fin].flags.iter().any(|f| f.changed);
                if final_args.is_empty() && !local_changed {
                    let help_cmd = self.nodes[fin].help_cmd;
                    for s in self.sorted_children(fin) {
                        if self.is_available(s) || Some(s) == help_cmd {
                            let name = self.name(s);
                            if name.starts_with(&to_complete) {
                                completions.push(format!("{name}\t{}", self.nodes[s].short));
                            }
                            directive = DIRECTIVE_NO_FILE_COMP;
                        }
                    }
                }
            }
        }
        if flag.is_none() || !flag_completion {
            if let Some(f) = self.nodes[fin].valid_args_fn.clone() {
                let (comps, d) = f(self, fin, &final_args, &to_complete);
                completions.extend(comps);
                directive = d;
            }
        }
        (fin, completions, directive, None)
    }
}

fn comp_debug(msg: &str, to_stderr: bool) {
    let msg = format!("[Debug] {msg}");
    if let Ok(path) = std::env::var("BASH_COMP_DEBUG_FILE") {
        if !path.is_empty() {
            use std::io::Write;
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .append(true)
                .create(true)
                .open(&path)
            {
                let _ = f.write_all(msg.as_bytes());
            }
        }
    }
    if to_stderr {
        eprint!("{msg}");
    }
}

fn directive_string(d: u32) -> String {
    if d >= DIRECTIVE_MAX {
        return format!("ERROR: unexpected ShellCompDirective value: {d}");
    }
    let names = [
        (DIRECTIVE_ERROR, "ShellCompDirectiveError"),
        (DIRECTIVE_NO_SPACE, "ShellCompDirectiveNoSpace"),
        (DIRECTIVE_NO_FILE_COMP, "ShellCompDirectiveNoFileComp"),
        (DIRECTIVE_FILTER_FILE_EXT, "ShellCompDirectiveFilterFileExt"),
        (DIRECTIVE_FILTER_DIRS, "ShellCompDirectiveFilterDirs"),
        (DIRECTIVE_KEEP_ORDER, "ShellCompDirectiveKeepOrder"),
    ];
    let v: Vec<&str> = names
        .iter()
        .filter(|(b, _)| d & b != 0)
        .map(|(_, n)| *n)
        .collect();
    if v.is_empty() {
        "ShellCompDirectiveDefault".into()
    } else {
        v.join(", ")
    }
}

/// The shell scripts cobra generates for a program named ghox.
pub fn completion_script(shell: &str, no_desc: bool) -> String {
    let s = match shell {
        "bash" => include_str!("completions/bash.txt"),
        "zsh" => include_str!("completions/zsh.txt"),
        "fish" => include_str!("completions/fish.txt"),
        _ => include_str!("completions/powershell.txt"),
    };
    // a checkout with autocrlf would embed CRLF; the scripts are LF (bash cannot read CRLF)
    let s = s.replace("\r\n", "\n");
    if no_desc {
        s.replace(" __complete ", " __completeNoDesc ")
    } else {
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completion_scripts_are_lf_only() {
        for shell in ["bash", "zsh", "fish", "powershell"] {
            let s = completion_script(shell, false);
            assert!(!s.is_empty() && !s.contains('\r'), "{shell}");
        }
    }

    fn cli() -> Cli {
        let root = Cmd::new("ghox")
            .short("s")
            .long("L")
            .version("0.2.0")
            .run(|_| {})
            .sub(
                Cmd::new("switch [account]")
                    .short("Switch")
                    .args(Args::Max(1))
                    .string_flag("method", "m", "", "m")
                    .bool_flag("force", "f", "f")
                    .run(|_| {}),
            )
            .sub(Cmd::new("log").short("Show activity log").run(|_| {}))
            .sub(
                Cmd::new("dlx [url]")
                    .short("dl")
                    .args(Args::Max(1))
                    .run(|_| {})
                    .sub(
                        Cmd::new("dir [url]")
                            .short("d")
                            .args(Args::Exact(1))
                            .int_flag("depth", "n", 10, "Max directory depth")
                            .run(|_| {}),
                    ),
            );
        Cli::new(root)
    }

    fn v(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn finds_commands_and_suggests() {
        let mut c = cli();
        c.init_default_help_cmd();
        c.init_default_completion_cmd();
        let (n, rest, r) = c.find(ROOT, &v(&["dlx", "-x", "dir", "u"]));
        // "-x" is unknown, so it is assumed to take "dir" as its value
        assert_eq!(
            (c.name(n).as_str(), rest.len(), r.is_ok()),
            ("dlx", 3, true)
        );
        let (_, _, r) = c.find(ROOT, &v(&["swich"]));
        assert_eq!(
            r.unwrap_err(),
            "unknown command \"swich\" for \"ghox\"\n\nDid you mean this?\n\tswitch\n"
        );
        let (n, rest, _) = c.find(ROOT, &v(&["switch", "-f", "work"]));
        assert_eq!((c.name(n).as_str(), rest), ("switch", v(&["-f", "work"])));
    }

    #[test]
    fn parses_flags_like_pflag() {
        let mut c = cli();
        let n = 4; // dlx dir
        assert_eq!(c.name(n), "dir");
        c.init_help_flag(n);
        assert!(c.parse_flags(n, &v(&["-n5", "x"])).is_ok());
        assert_eq!(c.flag_value(n, "depth").unwrap().value, "5");
        assert_eq!(c.nodes[n].parsed_args, v(&["x"]));
        assert_eq!(
            c.parse_flags(n, &v(&["--depth", "abc"])).unwrap_err(),
            "invalid argument \"abc\" for \"-n, --depth\" flag: strconv.ParseInt: parsing \"abc\": invalid syntax"
        );
        assert_eq!(
            c.parse_flags(n, &v(&["-q"])).unwrap_err(),
            "unknown shorthand flag: 'q' in -q"
        );
        assert_eq!(
            c.parse_flags(n, &v(&["--depth"])).unwrap_err(),
            "flag needs an argument: --depth"
        );
        assert_eq!(
            c.parse_flags(n, &v(&["-n"])).unwrap_err(),
            "flag needs an argument: 'n' in -n"
        );
        assert!(c.parse_flags(n, &v(&["--depth=0x10", "--", "-h"])).is_ok());
        assert_eq!(c.flag_value(n, "depth").unwrap().value, "16");
        assert_eq!(c.nodes[n].parsed_args, v(&["-h"]));
        assert_eq!(
            c.flag_usages(n),
            "  -n, --depth int   Max directory depth (default 10)\n  -h, --help        help for dir\n"
        );
    }
}
