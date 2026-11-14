use ayakashi_re::vm::{self, Vm, VmError};

fn record(kind: u8, parameter: u32, out: &mut Vec<u8>) {
    out.extend_from_slice(&(kind as u32).to_le_bytes());
    out.extend_from_slice(&parameter.to_le_bytes());
}

fn instruction(opcode: u16, args: &[(u8, u32)], out: &mut Vec<u8>) {
    let parameter = ((args.len() as u32) << 16) | opcode as u32;
    record(0, parameter, out);
    for &(kind, value) in args {
        record(kind, value, out);
    }
}

fn int(value: i32) -> (u8, u32) {
    (1, value as u32)
}

fn float(value: f32) -> (u8, u32) {
    (2, value.to_bits())
}

fn variable(relative_offset: i32) -> (u8, u32) {
    (4, relative_offset as u32)
}

fn evsc(records: &[u8]) -> Vec<u8> {
    let mut data = vec![0; 44];
    data[..8].copy_from_slice(b"EVSC4.00");
    data[8..12].copy_from_slice(&44u32.to_le_bytes());
    data[12..16].copy_from_slice(&((records.len() / 8) as u32).to_le_bytes());
    data.extend_from_slice(records);
    data
}

#[test]
fn goto_branches_to_a_relative_instruction_or_program_end() {
    let mut records = Vec::new();
    instruction(20, &[int(24)], &mut records);
    instruction(13, &[], &mut records);
    instruction(21, &[], &mut records);

    let mut vm = Vm::from_evsc(&evsc(&records), 4).unwrap();
    assert_eq!(vm.run(), Ok(()));
    assert!(vm.is_halted());
    assert_eq!(vm.steps(), 2);
}

#[test]
fn if_zero_branches_and_nonzero_falls_through() {
    let mut records = Vec::new();
    instruction(22, &[int(0), int(32)], &mut records);
    instruction(13, &[], &mut records);
    instruction(21, &[], &mut records);

    let mut vm = Vm::from_evsc(&evsc(&records), 4).unwrap();
    assert_eq!(vm.run(), Ok(()));
    assert_eq!(vm.steps(), 2);

    let mut records = Vec::new();
    instruction(22, &[int(1), int(0)], &mut records);
    instruction(21, &[], &mut records);
    let mut vm = Vm::from_evsc(&evsc(&records), 4).unwrap();
    assert_eq!(vm.run(), Ok(()));
    assert_eq!(vm.steps(), 2);
}

#[test]
fn mov_pushstack_and_stack_variables_use_relative_slots() {
    let mut records = Vec::new();
    instruction(23, &[float(1.5)], &mut records);
    instruction(13, &[variable(-1), int(0)], &mut records);
    instruction(22, &[variable(-1), int(72)], &mut records);
    instruction(13, &[], &mut records);
    instruction(21, &[], &mut records);

    let mut vm = Vm::from_evsc(&evsc(&records), 6).unwrap();
    assert_eq!(vm.run(), Ok(()));
    assert_eq!(vm.steps(), 4);
}

#[test]
fn popstack_removes_the_requested_number_of_top_slots() {
    let mut records = Vec::new();
    instruction(23, &[int(0)], &mut records);
    instruction(23, &[float(9.5)], &mut records);
    instruction(24, &[int(1)], &mut records);
    instruction(22, &[variable(-1), int(80)], &mut records);
    instruction(13, &[], &mut records);
    instruction(21, &[], &mut records);

    let mut vm = Vm::from_evsc(&evsc(&records), 7).unwrap();
    assert_eq!(vm.run(), Ok(()));
    assert_eq!(vm.steps(), 5);
}

#[test]
fn unsupported_opcodes_and_nested_expressions_fail_closed() {
    let mut records = Vec::new();
    instruction(14, &[], &mut records);
    let mut vm = Vm::from_evsc(&evsc(&records), 2).unwrap();
    assert_eq!(vm.run(), Err(VmError::Unsupported(14)));

    let mut records = Vec::new();
    instruction(23, &[], &mut records);
    let (kind, value) = variable(-1);
    instruction(13, &[(kind, value), int(5)], &mut records);
    let mut records_with_parent = Vec::new();
    instruction(23, &[(0, ((2u32) << 16) | 13)], &mut records_with_parent);
    records_with_parent.extend_from_slice(&records[8..]);
    instruction(21, &[], &mut records_with_parent);
    let mut vm = Vm::from_evsc(&evsc(&records_with_parent), 3).unwrap();
    assert_eq!(vm.run(), Err(VmError::Unsupported(23)));
}

#[test]
fn malformed_jumps_variables_and_stack_counts_are_rejected() {
    for target in [-8, 8, 1000] {
        let mut records = Vec::new();
        instruction(20, &[int(target)], &mut records);
        instruction(21, &[], &mut records);
        let mut vm = Vm::from_evsc(&evsc(&records), 3).unwrap();
        assert!(matches!(vm.run(), Err(VmError::InvalidJump(_))));
    }

    let mut records = Vec::new();
    instruction(13, &[variable(-1), int(5)], &mut records);
    let mut vm = Vm::from_evsc(&evsc(&records), 2).unwrap();
    assert_eq!(vm.run(), Err(VmError::InvalidStackVariable(-1)));

    let mut records = Vec::new();
    instruction(24, &[int(1)], &mut records);
    let mut vm = Vm::from_evsc(&evsc(&records), 2).unwrap();
    assert_eq!(vm.run(), Err(VmError::InvalidStackCount(1)));
}

#[test]
fn execution_is_bounded_for_a_branch_loop() {
    let mut records = Vec::new();
    instruction(22, &[int(0), int(0)], &mut records);
    let mut vm = Vm::from_evsc(&evsc(&records), 3).unwrap();
    assert_eq!(vm.run(), Err(VmError::StepLimit));
    assert_eq!(vm.steps(), 3);
}

#[test]
fn invalid_evsc_and_command_offsets_are_rejected() {
    assert_eq!(vm::parse_evsc(b"not EVSC"), Err(VmError::InvalidFormat));

    let mut data = evsc(&[]);
    data[8..12].copy_from_slice(&0u32.to_le_bytes());
    assert_eq!(vm::parse_evsc(&data), Err(VmError::InvalidFormat));
}
