#[test]
fn gen_stq_matches_upstream_oracle() {
    /* upstream gen_stq oracle harvested from develop @ b9bf8206. Cases retain
    upstream arity quirks: RESTART/CFG-RATE first arguments are ignored unless
    at least one trailing argument is present. */
    let cases = [
        ("RESTART", "a0a1000f01000000000000000000000000000000010d0a"),
        (
            "RESTART 1",
            "a0a1000f01000000000000000000000000000000010d0a",
        ),
        (
            "RESTART 1 x",
            "a0a1000f01010000000000000000000000000000000d0a",
        ),
        ("CFG-SERI 1 2 3", "a0a1000405010200060d0a"),
        ("CFG-FMT 1 2", "a0a10003090100080d0a"),
        ("CFG-RATE 1Hz 2 3 4 5 6", "a0a100081200020304050000120d0a"),
        ("CFG-RATE 20Hz", "a0a100081200000000000000120d0a"),
        ("CFG-RATE 7", "a0a100081200000000000000120d0a"),
        ("CFG-RATE", "a0a100081200000000000000120d0a"),
        (
            "CFG-BIN 10Hz 1 2 3 4 5 6 7",
            "a0a100091e04010203040506001d0d0a",
        ),
        ("GET-GLOEPH -7", "a0a100025bf9a20d0a"),
        ("FOO", ""),
        ("", ""),
    ];
    for (msg, hex) in cases {
        let mut buff = [0u8; 256];
        let n = mrtk_rcv::stq::gen_stq(msg, &mut buff);
        let got = buff[..n]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        assert_eq!(got, hex, "{msg}");
    }
}
