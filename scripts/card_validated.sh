#!/usr/bin/env bash
# st-card's tests under Vulkan's validation layer. The Vulkan on the processor forgives a missing barrier and a wrong
# layout; the layer names them, but only prints it.
#
# What is said behind the name goes to nextest: `--test encoder` and `--test offer`, by hand, are about a real card. They
# take a layer newer than Ubuntu 24.04's (VK_LAYER_PATH, LD_LIBRARY_PATH), because that one does not see that two queues
# wait for each other.
#
# The newer one also names VUID-StandaloneSpirv-None-10684, a known fault of the shader's compiler (gfx-rs/wgpu#11034)
# that no driver minds. It is left out here.
set -euo pipefail

out="$(mktemp)"
trap 'rm -f "$out"' EXIT
# The first two names are for layers of 2024 and before, the others for later ones.
if ! VK_INSTANCE_LAYERS=VK_LAYER_KHRONOS_validation \
  VK_LAYER_ENABLES=VK_VALIDATION_FEATURE_ENABLE_SYNCHRONIZATION_VALIDATION_EXT \
  VK_LAYER_VALIDATE_SYNC=1 VK_LAYER_SYNCVAL_SHADER_ACCESSES_HEURISTIC=1 VK_LOADER_DEBUG=layer \
  cargo nextest run --locked -p st-card "$@" --success-output immediate >"$out" 2>&1; then
  cat "$out"
  exit 1
fi
if ! grep -q 'Insert instance layer.*VK_LAYER_KHRONOS_validation' "$out"; then
  echo "::error::the validation layer is not there (vulkan-validationlayers)"
  exit 1
fi
# It is 0 when grep finds none, and then grep says so with an error.
faults="$(grep -F 'Validation Error' "$out" | grep -cvF VUID-StandaloneSpirv-None-10684 || true)"
if [ "$faults" != 0 ]; then
  # What is wrong stands in the lines after the name.
  grep -FA4 'Validation Error' "$out"
  echo "::error::the validation layer found the faults above"
  exit 1
fi
grep -F Summary "$out"
echo "the validation layer found nothing"
