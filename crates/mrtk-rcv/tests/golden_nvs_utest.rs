#[test]
fn gen_nvs_matches_upstream_oracle() {
    /* upstream gen_nvs oracle harvested from develop @ b9bf8206; hexadecimal
    expectations include the upstream's non-stuffed DLE/ETX tail exactly. */
    let cases = [
        ("CFG-PVTRATE 5", "10d702051003"),
        ("CFG-PVTRATE", "10d7021003"),
        ("CFG-RAWRATE 2", "10f4051003"),
        ("CFG-RAWRATE 5", "10f4021003"),
        ("CFG-RAWRATE 10", "10f4011003"),
        ("CFG-RAWRATE 1", "10f40a1003"),
        ("CFG-RAWRATE", "10f41003"),
        ("CFG-SMOOTH", "10d70301001003"),
        ("CFG-BINR 01 0A fF 123", "10010aff121003"),
        ("FOO", ""),
        ("", ""),
    ];
    for (msg, hex) in cases {
        let mut buff = [0u8; 256];
        let n = mrtk_rcv::nvs::gen_nvs(msg, &mut buff);
        let got = buff[..n]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        assert_eq!(got, hex, "{msg}");
    }
}
