use crate::{decode_evsc, EvscCommand};
use std::collections::HashMap;

const MAX_NESTING: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Operand {
    Integer(i32),
    Float(u32),
    StackVariable(i32),
    Unsupported,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Operation {
    Mov { destination: i32, value: Operand },
    Goto(Operand),
    End,
    If { condition: Operand, target: Operand },
    PushStack(Operand),
    PopStack(Operand),
    Unsupported(u16),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instruction {
    offset: usize,
    next_offset: usize,
    operation: Operation,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VmError {
    InvalidFormat,
    InvalidJump(i64),
    InvalidStackVariable(i32),
    InvalidStackCount(i64),
    InvalidNumber(u16),
    Unsupported(u16),
    StepLimit,
}

#[derive(Debug)]
pub struct Vm {
    instructions: Vec<Instruction>,
    instruction_by_offset: HashMap<usize, usize>,
    instruction_pointer: usize,
    stack: Vec<f64>,
    steps: usize,
    step_limit: usize,
    halted: bool,
}

pub fn parse_evsc(data: &[u8]) -> Result<Vec<Instruction>, VmError> {
    if data.len() < 44
        || u32::from_le_bytes(data[8..12].try_into().map_err(|_| VmError::InvalidFormat)?) < 44
    {
        return Err(VmError::InvalidFormat);
    }
    let commands = decode_evsc(data).map_err(|_| VmError::InvalidFormat)?;
    parse_commands(&commands)
}

fn parse_commands(commands: &[EvscCommand]) -> Result<Vec<Instruction>, VmError> {
    let mut instructions = Vec::new();
    let mut index = 0usize;
    while index < commands.len() {
        let (instruction, next) = parse_instruction(commands, index, 0)?;
        if next <= index {
            return Err(VmError::InvalidFormat);
        }
        instructions.push(instruction);
        index = next;
    }
    Ok(instructions)
}

fn parse_instruction(
    commands: &[EvscCommand],
    index: usize,
    depth: usize,
) -> Result<(Instruction, usize), VmError> {
    if depth > MAX_NESTING {
        return Err(VmError::InvalidFormat);
    }
    let command = commands.get(index).ok_or(VmError::InvalidFormat)?;
    if command.kind != 0 {
        return Err(VmError::InvalidFormat);
    }

    let opcode = (command.parameter & 0xffff) as u16;
    let argument_count = (command.parameter >> 16) as usize;
    if argument_count > commands.len().saturating_sub(index + 1) {
        return Err(VmError::InvalidFormat);
    }

    let mut next = index + 1;
    let mut arguments = Vec::with_capacity(argument_count);
    for _ in 0..argument_count {
        let (operand, after_operand) = parse_operand(commands, next, depth + 1)?;
        arguments.push(operand);
        next = after_operand;
    }

    let operation = match (opcode, arguments.as_slice()) {
        (13, [Operand::StackVariable(destination), value]) if is_number(*value) => Operation::Mov {
            destination: *destination,
            value: *value,
        },
        (20, [target]) if is_number(*target) => Operation::Goto(*target),
        (21, []) => Operation::End,
        (22, [condition, target]) if is_number(*condition) && is_number(*target) => Operation::If {
            condition: *condition,
            target: *target,
        },
        (23, [value]) if is_number(*value) => Operation::PushStack(*value),
        (24, [count]) if is_number(*count) => Operation::PopStack(*count),
        _ => Operation::Unsupported(opcode),
    };

    Ok((
        Instruction {
            offset: index.checked_mul(8).ok_or(VmError::InvalidFormat)?,
            next_offset: next.checked_mul(8).ok_or(VmError::InvalidFormat)?,
            operation,
        },
        next,
    ))
}

fn parse_operand(
    commands: &[EvscCommand],
    index: usize,
    depth: usize,
) -> Result<(Operand, usize), VmError> {
    let command = commands.get(index).ok_or(VmError::InvalidFormat)?;
    if command.kind == 0 {
        let (_, next) = parse_instruction(commands, index, depth)?;
        return Ok((Operand::Unsupported, next));
    }

    let operand = match command.kind {
        1 => Operand::Integer(command.parameter as i32),
        2 => Operand::Float(command.parameter),
        4 => Operand::StackVariable(command.parameter as i32),
        _ => Operand::Unsupported,
    };
    Ok((operand, index + 1))
}

fn is_number(operand: Operand) -> bool {
    matches!(
        operand,
        Operand::Integer(_) | Operand::Float(_) | Operand::StackVariable(_)
    )
}

impl Vm {
    pub fn from_evsc(data: &[u8], step_limit: usize) -> Result<Self, VmError> {
        Ok(Self::new(parse_evsc(data)?, step_limit))
    }

    pub fn new(instructions: Vec<Instruction>, step_limit: usize) -> Self {
        let instruction_by_offset = instructions
            .iter()
            .enumerate()
            .map(|(index, instruction)| (instruction.offset, index))
            .collect();
        Self {
            instructions,
            instruction_by_offset,
            instruction_pointer: 0,
            stack: Vec::new(),
            steps: 0,
            step_limit,
            halted: false,
        }
    }

    pub fn run(&mut self) -> Result<(), VmError> {
        while !self.step()? {}
        Ok(())
    }

    pub fn step(&mut self) -> Result<bool, VmError> {
        if self.halted || self.instruction_pointer >= self.instructions.len() {
            self.halted = true;
            return Ok(true);
        }
        if self.steps >= self.step_limit {
            return Err(VmError::StepLimit);
        }

        let instruction = self.instructions[self.instruction_pointer].clone();
        self.steps += 1;
        match instruction.operation {
            Operation::Mov { destination, value } => {
                let index = self.stack_index(destination)?;
                self.stack[index] = self.number_f64(value, 13)?;
                self.instruction_pointer += 1;
            }
            Operation::Goto(target) => {
                let target = self.number_s64(target, 20)?;
                self.jump(target)?;
            }
            Operation::End => self.halted = true,
            Operation::If { condition, target } => {
                let condition = self.number_s64(condition, 22)?;
                let target = self.number_s64(target, 22)?;
                if condition == 0 {
                    self.jump(target)?;
                } else {
                    self.instruction_pointer += 1;
                }
            }
            Operation::PushStack(value) => {
                let value = self.number_f64(value, 23)?;
                self.stack.push(value);
                self.instruction_pointer += 1;
            }
            Operation::PopStack(count) => {
                let count = self.number_s64(count, 24)?;
                let count =
                    u32::try_from(count).map_err(|_| VmError::InvalidStackCount(count))? as usize;
                if count > self.stack.len() {
                    return Err(VmError::InvalidStackCount(count as i64));
                }
                self.stack.truncate(self.stack.len() - count);
                self.instruction_pointer += 1;
            }
            Operation::Unsupported(opcode) => return Err(VmError::Unsupported(opcode)),
        }
        Ok(self.halted)
    }

    fn jump(&mut self, target: i64) -> Result<(), VmError> {
        let target = u32::try_from(target).map_err(|_| VmError::InvalidJump(target))? as usize;
        let end_offset = self
            .instructions
            .last()
            .map_or(0, |instruction| instruction.next_offset);
        if target == end_offset {
            self.instruction_pointer = self.instructions.len();
            return Ok(());
        }
        self.instruction_pointer = self
            .instruction_by_offset
            .get(&target)
            .copied()
            .ok_or(VmError::InvalidJump(target as i64))?;
        Ok(())
    }

    fn number_f64(&self, operand: Operand, opcode: u16) -> Result<f64, VmError> {
        match operand {
            Operand::Integer(value) => Ok(value as f64),
            Operand::Float(bits) => Ok(f32::from_bits(bits) as f64),
            Operand::StackVariable(offset) => Ok(self.stack[self.stack_index(offset)?]),
            Operand::Unsupported => Err(VmError::Unsupported(opcode)),
        }
    }

    fn number_s64(&self, operand: Operand, opcode: u16) -> Result<i64, VmError> {
        match operand {
            Operand::Integer(value) => Ok(value as i64),
            Operand::Float(bits) => {
                to_i64(f32::from_bits(bits) as f64).ok_or(VmError::InvalidNumber(opcode))
            }
            Operand::StackVariable(offset) => {
                to_i64(self.stack[self.stack_index(offset)?]).ok_or(VmError::InvalidNumber(opcode))
            }
            Operand::Unsupported => Err(VmError::Unsupported(opcode)),
        }
    }

    fn stack_index(&self, relative_offset: i32) -> Result<usize, VmError> {
        let index = self.stack.len() as i64 + i64::from(relative_offset);
        usize::try_from(index)
            .ok()
            .filter(|&index| index < self.stack.len())
            .ok_or(VmError::InvalidStackVariable(relative_offset))
    }

    pub fn steps(&self) -> usize {
        self.steps
    }

    pub fn is_halted(&self) -> bool {
        self.halted
    }

    pub fn instruction_pointer(&self) -> usize {
        self.instructions.get(self.instruction_pointer).map_or_else(
            || self.instructions.last().map_or(0, |last| last.next_offset),
            |instruction| instruction.offset,
        )
    }
}

fn to_i64(value: f64) -> Option<i64> {
    if !value.is_finite() || value < i64::MIN as f64 || value >= -(i64::MIN as f64) {
        return None;
    }
    Some(value.trunc() as i64)
}
