//! Factory, escrow, registry and site registry together in one `Env`.
//! See spec "Invariants and test plan > Test layers".
#![no_std]

#[cfg(test)]
mod cost;
#[cfg(test)]
mod setup;
#[cfg(test)]
mod sites;

#[cfg(test)]
mod test;
