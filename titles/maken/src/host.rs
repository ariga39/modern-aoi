use aoi_assets::aoimy01::HostOpcode;
use aoi_core::{
    adapter::serde_json,
    vm::{
        Instruction, Opcode,
        calc::Vars,
        prng::Random,
        runtime::{Boundary, Stage, VmError, VmHost},
    },
};

pub fn opcode(byte: u8) -> Option<HostOpcode> {
    let (name, arity) = match byte {
        0x43 => ("@BGMT", 1),
        0x54 => ("@CHSETEX", 11),
        0x55 => ("@CHSETEXO", 11),
        0x58 => ("@CHCLSEX", 9),
        0x59 => ("@CHCLSEXO", 9),
        0x76 => ("@EVREAD", 5),
        0x77 => ("@EVREADSET", 5),
        0x80 => ("@DEFBG", 3),
        0x81 => ("@FRAMEOUT", 0),
        0x82 => ("@VOICE", 4),
        0x83 => ("@TURNADD", 1),
        0x84 => ("@SUCSAVE", 0),
        0x85 => ("@SUCLOAD", 7),
        0x86 => ("@TIMEADD", 3),
        0x87 => ("@OFFICEBG", 1),
        0x88 => ("@SUCSCR", 0),
        0x8a => ("@WEAPONSTATE", 3),
        0x8b => ("@WEAPONLVSET", 2),
        0x8c => ("@WEAPONEQUIP", 1),
        0x8d => ("@WEAPONCARRY", 2),
        0x94 => ("@ITEMSTATE", 4),
        0x95 => ("@ITEMLVSET", 2),
        0x96 => ("@ITEMCARRY", 2),
        0x9e => ("@MATERIALNUM", 2),
        0x9f => ("@MATERIALADD", 2),
        0xa8 => ("@SKILLSTATE", 3),
        0xa9 => ("@SKILLLVSET", 2),
        0xaa => ("@SKILLCARRY", 2),
        0xb2 => ("@UNITSET", 5),
        0xb3 => ("@UNITSEARCH", 3),
        0xb4 => ("@UNITDEL", 1),
        0xc6 => ("@QUESTCHECK", 0),
        0xd0 => ("@DUNWARP", 6),
        0xe4 => ("@PLSTATESET", 3),
        0xe5 => ("@PLPICSET", 3),
        _ => return None,
    };
    Some(HostOpcode { byte, name, arity })
}

impl VmHost for super::Data {
    fn execute(
        &self,
        instruction: &Instruction,
        _: &mut Vars,
        _: &mut Stage,
        _: &mut serde_json::Value,
        _: &mut Random,
    ) -> Result<Option<Boundary>, VmError> {
        // New-game initialization reaches equipment setup before the first message.
        if matches!(instruction.opcode, Opcode::Host(h) if h.byte == 0x8b) {
            return Ok(Some(Boundary::Custom("equipment".into())));
        }
        Err(VmError::Invalid(format!(
            "unsupported boot command {}",
            instruction.opcode.name()
        )))
    }
}

#[test]
fn decode_host_commands() {
    use aoi_assets::aoimy01::{Opcode, decode_with};
    let commands = [
        (0x43, 1),
        (0x54, 11),
        (0x55, 11),
        (0x58, 9),
        (0x59, 9),
        (0x76, 5),
        (0x77, 5),
        (0x80, 3),
        (0x81, 0),
        (0x82, 4),
        (0x83, 1),
        (0x84, 0),
        (0x85, 7),
        (0x86, 3),
        (0x87, 1),
        (0x88, 0),
        (0x8a, 3),
        (0x8b, 2),
        (0x8c, 1),
        (0x8d, 2),
        (0x94, 4),
        (0x95, 2),
        (0x96, 2),
        (0x9e, 2),
        (0x9f, 2),
        (0xa8, 3),
        (0xa9, 2),
        (0xaa, 2),
        (0xb2, 5),
        (0xb3, 3),
        (0xb4, 1),
        (0xc6, 0),
        (0xd0, 6),
        (0xe4, 3),
        (0xe5, 3),
    ];
    assert_eq!((0..=255).filter_map(opcode).count(), commands.len());
    for (byte, arity) in commands {
        let mut body = vec![byte];
        body.resize(1 + arity, 0);
        let code = decode_with(&body, opcode).unwrap();
        assert_eq!(code.len(), 1);
        assert_eq!(code[0].opcode, Opcode::Host(opcode(byte).unwrap()));
        assert_eq!(code[0].operands.len(), arity);
        if arity > 0 {
            assert!(decode_with(&body[..arity], opcode).is_err());
        }
    }
}
