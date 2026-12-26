#!/usr/bin/env bash
# Copyright 2026 Open Rattle contributors
# SPDX-License-Identifier: Apache-2.0
# Usage: stack/deploy/validate.sh DEPLOY
#
# Lets OpenTofu read the setup that the program DEPLOY writes: every resource,
# every argument and every reference has to exist in Google's provider. It asks
# no cloud and needs no account. The provider is the one in google.lock.hcl,
# which OpenTofu downloads and compares with the hashes there.
set -euo pipefail
deploy=$1
here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cp "$here/google.lock.hcl" "$work/.terraform.lock.hcl"
"$deploy" google-setup notes ghcr.io/you/notes:1.0 > "$work/main.tf"
cd "$work"
tofu init -backend=false -input=false -lockfile=readonly -no-color > init.log || { cat init.log; exit 1; }
tofu fmt -check -diff -no-color
tofu validate -no-color
