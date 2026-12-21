#!/bin/bash

set -euo pipefail

cd -- "$(dirname -- "${BASH_SOURCE[0]}")"

wasm-pack build momo.rs --target web --profile web --out-dir ../www/momo -- --locked

cd www
npm ci
npm run lint
npm test
