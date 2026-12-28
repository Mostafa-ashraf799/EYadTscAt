use eyadtscat::invite::Invite;

#[test]
fn codes_round_trip_and_damaged_ones_are_refused() {
    for address in ["192.168.1.10:7000", "[fd00::5]:7000"] {
        let invite = Invite { address: address.parse().unwrap(), bridge: "a1".repeat(32), hub: "b2".repeat(32) };
        let code = invite.code();
        assert_eq!(Invite::parse(&format!(" \"{code}\" ")), Some(invite));
        assert_eq!(Invite::parse(&code[..code.len() - 1]), None);
    }
    let ids = format!("{}-{}", "a".repeat(64), "b".repeat(64));
    for bad in ["0.0.0.0:7000", "10.0.0.1:0", "example.com:7000"] {
        assert_eq!(Invite::parse(&format!("EYAD1-{bad}-{ids}")), None, "{bad}");
    }
}
