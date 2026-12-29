- **Cargo and the compiler tell which tests a change affects:** a file that a raw text, a text over two lines, a macro or an
  attribute names picks the test that reads it, and a word in a comment picks none. A build script counts by what it prints
  to cargo, under any name of its file. A program below a folder `examples` is a program, and a feature such as `testnet` is
  none for tests.
