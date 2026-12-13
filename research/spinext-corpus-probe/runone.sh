#!/bin/sh
# Copyright 2026 the Shapeland Authors
# SPDX-License-Identifier: Apache-2.0 OR MIT

n=$(echo "$1" | tr / _)
mkdir -p orc
perl -e 'alarm 240; exec @ARGV' ./target/release/oracle "$1" > "orc/$n.txt" 2>&1 || echo "EXIT $?" >> "orc/$n.txt"
