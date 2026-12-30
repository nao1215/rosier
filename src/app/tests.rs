use super::place_in;

#[test]
fn a_place_is_read_once_all_of_it_is_there() {
    for early in ["", "11", "1100 7", "1100 770"] {
        assert_eq!(place_in(early), None, "{early:?}");
    }
    assert_eq!(place_in("1100 770\n"), Some((1100.0, 770.0)));
    assert_eq!(place_in("1100 770 \r\n"), Some((1100.0, 770.0)), "as cmd.exe writes it");
}
