use nes_core::cartridge::Cartridge;
use nes_core::cheats::{parse_code, CheatError, CheatKind, MemorySearch, SearchFilter};
use nes_core::controller::Button;
use nes_core::Emulator;

fn rom(prg_first_byte: u8) -> Vec<u8> {
    let mut prg = vec![0u8; 16384];
    prg[0] = prg_first_byte;
    // Reset vector -> $8000, where an infinite JMP loop keeps the CPU busy.
    prg[0x3FFC] = 0x00;
    prg[0x3FFD] = 0x80;
    prg[1] = 0x4C;
    prg[2] = 0x01;
    prg[3] = 0x80;
    let mut data = vec![b'N', b'E', b'S', 0x1A, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    data.extend_from_slice(&prg);
    data.extend_from_slice(&vec![0u8; 8192]);
    data
}

#[test]
fn six_letter_game_genie_codes_decode() {
    // Well-known Super Mario Bros. lives codes.
    assert_eq!(
        parse_code("SXIOPO"),
        Ok(CheatKind::GameGenie {
            addr: 0x91D9,
            value: 0xAD,
            compare: None
        })
    );
    assert_eq!(
        parse_code("gossip"),
        Ok(CheatKind::GameGenie {
            addr: 0xD1DD,
            value: 0x14,
            compare: None
        })
    );
}

#[test]
fn eight_letter_game_genie_codes_carry_a_compare_value() {
    assert_eq!(
        parse_code("SXIOPOAA"),
        Ok(CheatKind::GameGenie {
            addr: 0x91D9,
            value: 0xA5,
            compare: Some(0x08)
        })
    );
}

#[test]
fn ram_codes_parse_in_several_spellings() {
    let expected = Ok(CheatKind::Ram {
        addr: 0x0075,
        value: 0x09,
    });
    assert_eq!(parse_code("0075:09"), expected);
    assert_eq!(parse_code("75 9"), expected);
    assert_eq!(parse_code(" 0075:09 "), expected);
}

#[test]
fn bad_codes_explain_what_is_wrong() {
    assert_eq!(parse_code(""), Err(CheatError::Empty));
    assert_eq!(parse_code("SXIO"), Err(CheatError::BadLength(4)));
    assert_eq!(parse_code("SXIOPB"), Err(CheatError::BadLetter('B')));
    assert_eq!(parse_code("0900:01"), Err(CheatError::BadRam));
    assert_eq!(parse_code("zz:01"), Err(CheatError::BadRam));
}

#[test]
fn game_genie_patches_what_the_cpu_reads() {
    let mut emulator = Emulator::new(Cartridge::from_bytes(&rom(0xEA)).unwrap());
    use nes_core::cpu::CpuBus;
    assert_eq!(emulator.bus.read(0x8000), 0xEA);
    // Unconditional patch.
    emulator.set_cheats(&[CheatKind::GameGenie {
        addr: 0x8000,
        value: 0x42,
        compare: None,
    }]);
    assert_eq!(emulator.bus.read(0x8000), 0x42);
    // A compare value that does not match leaves the byte alone.
    emulator.set_cheats(&[CheatKind::GameGenie {
        addr: 0x8000,
        value: 0x42,
        compare: Some(0x00),
    }]);
    assert_eq!(emulator.bus.read(0x8000), 0xEA);
    emulator.set_cheats(&[CheatKind::GameGenie {
        addr: 0x8000,
        value: 0x42,
        compare: Some(0xEA),
    }]);
    assert_eq!(emulator.bus.read(0x8000), 0x42);
    emulator.set_cheats(&[]);
    assert_eq!(emulator.bus.read(0x8000), 0xEA);
}

#[test]
fn ram_codes_are_held_every_frame() {
    let mut emulator = Emulator::new(Cartridge::from_bytes(&rom(0xEA)).unwrap());
    emulator.set_cheats(&[CheatKind::Ram {
        addr: 0x0075,
        value: 0x09,
    }]);
    emulator.run_frame();
    assert_eq!(emulator.ram()[0x75], 0x09);
    // Whatever the game writes in between is put back by the next frame.
    emulator.bus.ram[0x75] = 0x00;
    emulator.run_frame();
    assert_eq!(emulator.ram()[0x75], 0x09);
    emulator.set_button(0, Button::A, true);
}

#[test]
fn memory_search_narrows_to_the_changing_address() {
    let mut ram = vec![0u8; 2048];
    let mut search = MemorySearch::default();
    search.start(&ram);
    assert_eq!(search.candidates().len(), 2048);

    // A lives counter: 3, then 2 after losing a life.
    ram[0x75] = 3;
    ram[0x100] = 9;
    search.narrow(&ram, SearchFilter::Equal(3));
    assert_eq!(search.candidates(), &[0x75]);

    ram[0x75] = 2;
    search.narrow(&ram, SearchFilter::Decreased);
    assert_eq!(search.candidates(), &[0x75]);
    search.narrow(&ram, SearchFilter::Unchanged);
    assert_eq!(search.candidates(), &[0x75]);
    search.narrow(&ram, SearchFilter::Changed);
    assert!(search.candidates().is_empty());
}
