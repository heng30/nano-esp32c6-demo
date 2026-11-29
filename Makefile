# 逐个 crate 单独 cargo check：workspace 级构建会把所有成员的特性取并集，必须分目录。
# esp32c6-top50 是只读上游克隆，已从根 Cargo.toml exclude，这里同样跳过。
DIRS := $(patsubst %/Cargo.toml,%,$(filter-out esp32c6-top50/%,$(wildcard */Cargo.toml) $(wildcard lib/*/Cargo.toml)))

.PHONY: check
check:
	@failed=""; \
	for d in $(DIRS); do \
	  printf '\n=== %s ===\n' "$$d"; \
	  ( cd "$$d" && if [ -f shell.nix ]; then nix-shell --run 'cargo check'; else cargo check; fi ) || failed="$$failed $$d"; \
	done; \
	if [ -n "$$failed" ]; then printf '\nfailed crates:%s\n' "$$failed"; exit 1; fi; \
	printf '\nall %s crates ok\n' "$(words $(DIRS))"
