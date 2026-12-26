#!/bin/bash
# Writes programs.txt beside it: what pytest, unittest, jest and go test print of tests that pass, fail and are not there.
# Needs uv, node and go. It installs pytest and jest into a new folder, without any sign-in.
here=$(cd "$(dirname "$0")" && pwd)
new=$(mktemp -d) && work=$(cd "$new" && pwd -P) && cd "$work" || exit 1
node=$(dirname "$(command -v node)")
path="$work/venv/bin:$work/js/node_modules/.bin:$node:$(dirname "$(command -v uv)"):$(dirname "$(command -v go)"):/usr/bin:/bin"
clean() { env -i HOME="$work/home" PATH="$path" "$@"; }
run() {
  echo "#### $*"
  clean "$@" 2>&1 | sed "s|$work|/work|g"
}
mkdir home js go go/none py
: > home/empty
clean uv --no-config venv -q venv
clean uv --no-config pip install -q --python venv/bin/python --only-binary :all: pytest==9.2.0
echo '{"private":true}' > js/package.json
(cd js && clean npm install --silent --ignore-scripts --no-audit --no-fund --userconfig "$work/home/empty" jest@30.5.2)

cat > py/test_some.py <<'P'
import pytest
def test_one(): pass
def test_two(): pass
def test_three(): assert 1 == 2
@pytest.mark.skip
def test_four(): pass
P
cat > py/unit_some.py <<'P'
import unittest
class T(unittest.TestCase):
    def test_a(self): pass
    def test_b(self): self.fail()
class Empty(unittest.TestCase): pass
P
echo 'test("a", () => {}); test("b", () => { expect(1).toBe(2) }); test.skip("c", () => {})' > js/some.test.js
echo 'test("a", () => {})' > js/good.test.js
printf 'module x\ngo 1.21\n' > go/go.mod
cat > go/x_test.go <<'P'
package x
import "testing"
func TestA(t *testing.T) {}
func TestB(t *testing.T) { t.Run("in", func(t *testing.T) {}); t.Fail() }
func TestC(t *testing.T) { t.Skip() }
P
echo 'package none' > go/none/a.go
{
  cd "$work/py"
  run pytest -p no:cacheprovider test_some.py
  run pytest -p no:cacheprovider -q test_some.py -k one
  run pytest -p no:cacheprovider test_some.py -k nothing
  run python -m unittest unit_some
  run python -m unittest unit_some.Empty
  cd "$work/js"
  run jest
  run jest --passWithNoTests nothing
  run jest good -t nothing
  cd "$work/go"
  run go test ./...
  run go test -run TestA ./...
  run go test -v ./...
  run go test -run Nothing ./...
} > "$here/programs.txt"
chmod -R u+w "$work" && rm -r "$work"
