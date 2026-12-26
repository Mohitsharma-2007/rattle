"""free_ports.py refuses a port read from a dropped listener."""
import unittest

import free_ports


class FreePorts(unittest.TestCase):
    def test_a_port_from_a_dropped_listener_is_refused(self):
        text = 'let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();\n'
        self.assertEqual(len(free_ports.problems("a.rs", text)), 1)

    def test_a_tuple_address_is_refused_too(self):
        text = 'let p = TcpListener::bind(("127.0.0.1", 0)).unwrap().local_addr().unwrap().port();\n'
        self.assertEqual(len(free_ports.problems("a.rs", text)), 1)

    def test_a_question_mark_or_expect_chain_is_refused(self):
        for text in ('let p = TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();\n',
                     'let p = TcpListener::bind("[::1]:0").expect("bind").local_addr().unwrap().port();\n'):
            self.assertEqual(len(free_ports.problems("a.rs", text)), 1, text)

    def test_a_kept_listener_passes(self):
        text = ('let listener = TcpListener::bind("127.0.0.1:0").unwrap();\n'
                'let port = listener.local_addr().unwrap().port();\n')
        self.assertEqual(free_ports.problems("a.rs", text), [])

    def test_no_comment_excuses_a_probe_for_a_closed_port(self):
        text = ('// free-port-probe: nothing listens\n'
                'let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();\n')
        self.assertEqual(len(free_ports.problems("a.rs", text)), 1)

    def test_bind_then_drop_on_later_lines_is_refused(self):
        text = ('fn a() {\n'
                '    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();\n'
                '    let address = listener.local_addr().unwrap();\n'
                '    drop(listener);\n'
                '    assert!(TcpStream::connect(address).is_err());\n'
                '}\n')
        self.assertEqual([line.split(":")[1] for line in free_ports.problems("a.rs", text)], ["2"])

    def test_a_block_whose_value_is_the_port_is_refused(self):
        text = ('fn free_port() -> u16 {\n'
                '    let listener = TcpListener::bind("127.0.0.1:0").unwrap();\n'
                '    listener.local_addr().unwrap().port()\n'
                '}\n')
        self.assertEqual(len(free_ports.problems("a.rs", text)), 1)

    def test_a_listener_from_a_helper_that_is_dropped_is_refused(self):
        text = ('fn a() {\n'
                '    let (listener, address) = bind();\n'
                '    drop(listener);\n'
                '    assert!(TcpStream::connect(address).is_err());\n'
                '}\n')
        self.assertEqual([line.split(":")[1] for line in free_ports.problems("a.rs", text)], ["2"])

    def test_a_listener_from_a_helper_that_is_used_first_passes(self):
        text = ('fn a() {\n'
                '    let (listener, address) = bind();\n'
                '    connect(address);\n'
                '    drop(listener);\n'
                '    let (listener, address) = bind();\n'
                '    connect(address);\n'
                '}\n')
        self.assertEqual(free_ports.problems("a.rs", text), [])

    def test_a_listener_dropped_when_its_port_is_done_with_passes(self):
        text = ('fn a() {\n'
                '    let listener = TcpListener::bind("127.0.0.1:0").unwrap();\n'
                '    let port = listener.local_addr().unwrap().port();\n'
                '    connect(port);\n'
                '    drop(listener);\n'
                '}\n'
                'fn b(port: u16) {}\n')
        self.assertEqual(free_ports.problems("a.rs", text), [])

    @unittest.skipUnless((free_ports.ROOT / ".git").exists(), "ci_controls.py runs a copy that git does not know")
    def test_the_tree_has_none(self):
        self.assertEqual(free_ports.main([]), 0)


if __name__ == "__main__":
    unittest.main()
