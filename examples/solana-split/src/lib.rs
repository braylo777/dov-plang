//! A Solana test program that calls `seller_cents` from the object file of `examples/escrow_split.dov`.
//!
//! It moves no money and reads no account. Instruction data: mode (1) ‖ total (8) ‖ fee (8), little-endian.
//! The return data is the seller's cents. Local validator only: `node check.mjs` builds the numbers.
use solana_program::{
    account_info::AccountInfo, entrypoint, entrypoint::ProgramResult, program::set_return_data,
    program_error::ProgramError, pubkey::Pubkey,
};

extern "C" {
    /// `src/glue.c`: the .dov function. A wrong fee calls the Solana `abort` syscall and does not return.
    fn seller_cents(total: i64, fee: i64) -> i64;
}

/// The same rule in Rust: also 2 integers in, 1 out, not inlined, and a wrong fee stops the program.
#[inline(never)]
extern "C" fn seller_cents_rust(total: i64, fee: i64) -> i64 {
    assert!(
        fee >= 0 && fee < total,
        "the fee must be 0 or more and under the total"
    );
    total.checked_sub(fee).expect("no overflow")
}

entrypoint!(process);

fn process(_program: &Pubkey, _accounts: &[AccountInfo], data: &[u8]) -> ProgramResult {
    let data: &[u8; 17] = data
        .try_into()
        .map_err(|_| ProgramError::InvalidInstructionData)?;
    let int = |at: usize| i64::from_le_bytes(core::array::from_fn(|i| data[at + i]));
    let (total, fee) = (int(1), int(9));
    let cents = match data[0] {
        // SAFETY: a pure function of 2 integers, with the C ABI that `glue.c` gives it.
        0 => unsafe { seller_cents(total, fee) },
        1 => seller_cents_rust(total, fee),
        2 => total ^ fee, // no split: the cost of the rest of the program
        _ => return Err(ProgramError::InvalidInstructionData),
    };
    set_return_data(&cents.to_le_bytes());
    Ok(())
}
