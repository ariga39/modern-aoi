use super::Result;
use aoi_assets::{aoimy01, vfs_mount::Mount};
use aoi_core::adapter::Corpus;
use aoi_core::vm::{Instruction, Opcode, Target, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

pub fn playlist(m: &Mount, spec: &Corpus) -> Result<BTreeSet<i32>> {
    let mut ids = BTreeSet::new();
    for (a, n) in m
        .entries()
        .filter(|(a, n)| *a == spec.music && n.ends_with(spec.playlist_suffix))
    {
        let mut section = None;
        for line in std::str::from_utf8(&m.read(a, n)?)?.lines().map(str::trim) {
            if let Some(id) = line
                .strip_prefix("[ASTD_")
                .and_then(|s| s.strip_suffix(']'))
            {
                if section.replace(id.parse()?).is_some() {
                    return Err("missing playlist file".into());
                }
            } else if let Some(file) = line.strip_prefix("File = ")
                && (m.origin(a, file).is_none()
                    || !ids.insert(section.take().ok_or("missing playlist section")?))
            {
                return Err("invalid playlist entry".into());
            }
        }
        if section.is_some() {
            return Err("incomplete playlist".into());
        }
    }
    Ok(ids)
}

#[derive(Default)]
pub struct Audit {
    pub boxes: usize,
    pub scripts: usize,
    instructions: usize,
    opcodes: BTreeMap<&'static str, usize>,
    host_calls: BTreeMap<&'static str, usize>,
    host_operands: BTreeMap<&'static str, BTreeMap<&'static str, usize>>,
    branches: usize,
    messages: usize,
    references: BTreeMap<&'static str, usize>,
    dynamic: Vec<String>,
    linear_script: Option<BTreeSet<Opcode>>,
}
impl Audit {
    fn record(&mut self, op: &Instruction, site: impl FnOnce() -> String) {
        self.instructions += 1;
        *self.opcodes.entry(op.opcode.name()).or_default() += 1;
        if let Opcode::Host(host) = op.opcode {
            *self.host_calls.entry(host.name).or_default() += 1;
            let kinds = self.host_operands.entry(host.name).or_default();
            for arg in &op.operands {
                let kind = match arg.value {
                    _ if !arg.indirect.is_empty() => "Indirect",
                    Value::Integer(_) => "Integer",
                    Value::Text(_) => "Text",
                    Value::Omitted => "Omitted",
                    Value::Flag(_) => "Flag",
                    Value::Variable(_) => "Variable",
                    Value::Expression(_) => "Expression",
                };
                *kinds.entry(kind).or_default() += 1;
            }
        }
        if op.message_end_pc().is_some() {
            self.messages += 1;
        }
        match op.target {
            Some(Target::Computed) => self.dynamic.push(site()),
            Some(Target::Literal(_)) => self.branches += 1,
            None => {}
        }
    }

    pub fn scan(
        &mut self,
        m: &Mount,
        dir: &Path,
        bgm: &BTreeSet<i32>,
        spec: &Corpus,
    ) -> Result<()> {
        let mut archives = BTreeMap::new();
        for (a, n) in m
            .entries()
            .filter(|(a, n)| *a == spec.scripts && n.ends_with(spec.script_suffix))
        {
            archives.insert(n, m.read(a, n)?);
        }
        let directories = archives
            .iter()
            .map(|(&n, data)| Ok((n, aoimy01::directory(data)?)))
            .collect::<Result<BTreeMap<_, _>>>()?;
        self.boxes = directories.len();
        for (&archive, entries) in &directories {
            for (id, entry) in entries.iter().enumerate() {
                self.scripts += 1;
                let code = entry
                    .instructions_with(spec.opcode)
                    .map_err(|e| format!("{archive}[{id}]: {e}"))?;
                if code.is_empty() {
                    return Err("empty script".into());
                }
                if Some(archive) == spec.linear_script {
                    if entries.len() != 1 {
                        return Err("unexpected linear script entry count".into());
                    }
                    self.linear_script = Some(linear_script(&code, archive)?);
                }
                for op in &code {
                    let site = || format!("{archive}[{id}] PC {} {}", op.pc, op.opcode.name());
                    self.record(op, site);
                    use Opcode::*;
                    let value = |i: usize| &op.operands[i].value;
                    let text = |i: usize| match value(i) {
                        Value::Text(s) => Ok(s.as_str()),
                        _ => Err(format!("expected literal at {}", site())),
                    };
                    let (kind, valid) = match op.opcode {
                        Bgmp => (
                            "music",
                            matches!(value(0),Value::Integer(n) if bgm.contains(n)),
                        ),
                        Movie => {
                            let name = text(0)?;
                            (
                                "movie",
                                !name.contains(['/', '\\', ':']) && dir.join(name).is_file(),
                            )
                        }
                        Evnt | Evntset => {
                            if !op.operands[0].indirect.is_empty() {
                                self.dynamic.push(site());
                                continue;
                            }
                            let Value::Integer(index) = *value(0) else {
                                self.dynamic.push(site());
                                continue;
                            };
                            let name = if matches!(value(1), Value::Omitted) && op.opcode == Evnt {
                                archive
                            } else {
                                text(1)?
                            };
                            (
                                "script",
                                directories.get(name.to_lowercase().as_str()).is_some_and(
                                    |entries| {
                                        if op.opcode == Evntset {
                                            !entries.is_empty()
                                        } else {
                                            (index as usize) < entries.len()
                                        }
                                    },
                                ),
                            )
                        }
                        _ => {
                            match (spec.reference)(m, op).map_err(|e| format!("{}: {e}", site()))? {
                                Some(r) => r,
                                None => continue,
                            }
                        }
                    };
                    if !valid {
                        return Err(format!("unresolved {kind} at {}", site()).into());
                    }
                    *self.references.entry(kind).or_default() += 1;
                }
            }
        }
        Ok(())
    }
    pub fn report(&self, spec: &Corpus) -> Result<()> {
        println!(
            "instructions={} messages={} literal branches={} references={:?}",
            self.instructions, self.messages, self.branches, self.references
        );
        println!("distinct opcodes={} {:?}", self.opcodes.len(), self.opcodes);
        for (name, calls) in &self.host_calls {
            let kinds = &self.host_operands[name];
            println!(
                "host {name} calls={calls} operand kinds={} {kinds:?}",
                kinds.len()
            );
        }
        println!("unresolved dynamic targets={}", self.dynamic.len());
        for site in &self.dynamic {
            println!("  {site}");
        }
        let Some(name) = spec.linear_script else {
            return Ok(());
        };
        let commands = self.linear_script.as_ref().ok_or("missing linear script")?;
        println!(
            "{}: {:?}, strategic hooks={}",
            name,
            commands.iter().map(|x| x.name()).collect::<Vec<_>>(),
            commands.iter().filter(|&&x| (spec.strategic)(x)).count()
        );
        Ok(())
    }
}

// Only enforce straight-line execution for the configured script.
fn linear_script(code: &[Instruction], name: &str) -> Result<BTreeSet<Opcode>> {
    let mut commands = BTreeSet::new();
    for (i, op) in code.iter().enumerate() {
        commands.insert(op.opcode);
        if op.target.is_some()
            || matches!(op.opcode, Opcode::Evnt | Opcode::Evntrnd | Opcode::Return)
        {
            return Err("unexpected linear script control flow".into());
        }
        if matches!(op.opcode, Opcode::Exit | Opcode::Gotitle) {
            println!(
                "{name} reachable={} of {}, first message end={:?}, exit PC={}",
                i + 1,
                code.len(),
                code[..i].iter().find_map(Instruction::message_end_pc),
                op.pc
            );
            return Ok(commands);
        }
    }
    Err("missing linear script exit".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn decoded_inventory() {
        let code = aoimy01::decode_with(
            &[
                0xff, 0x82, 0, 0, 0, 1, 0x88, 1, 65, 0, 0, 0xff, 2, 0, 1, 1, 1, 66, 0, 0, 0x15, 2,
                0, 1, 0x15, 0x82, 0, 0, 0, 0,
            ],
            |byte| {
                Some(aoimy01::HostOpcode {
                    byte,
                    arity: 3,
                    name: "sample",
                })
            },
        )
        .unwrap();
        let mut audit = Audit::default();
        for op in &code {
            audit.record(op, || format!("sample {}", op.pc));
        }
        assert_eq!(audit.instructions, 4);
        assert_eq!(
            audit.opcodes,
            BTreeMap::from([("sample", 2), (Opcode::Goto.name(), 2)])
        );
        assert_eq!(audit.host_calls["sample"], 2);
        assert_eq!(
            audit.host_operands["sample"],
            BTreeMap::from([
                ("Integer", 1),
                ("Text", 1),
                ("Omitted", 2),
                ("Variable", 1),
                ("Expression", 1),
            ])
        );
        assert_eq!(audit.branches, 1);
        assert_eq!(audit.dynamic, ["sample 20"]);
    }

    #[test]
    fn exit_stops_reachability() {
        let code = aoimy01::decode(&[0x2b, 0x78, 0x2a, 0]).unwrap();
        let seen = linear_script(&code, "example").unwrap();
        assert_eq!(seen, BTreeSet::from([Opcode::Run, Opcode::Exit]));
        assert!(
            linear_script(
                &aoimy01::decode(&[0x15, 0x82, 0, 0, 0, 0]).unwrap(),
                "example"
            )
            .is_err()
        );
    }
}
