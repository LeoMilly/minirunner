import type { AppConfig } from "../types";

export function routeYaml(config: AppConfig): string {
  const mac =
    config.providers.find((provider) => provider.kind === "local")?.label ??
    "minirunner-linux";
  const fallback =
    config.providers.find((provider) => provider.kind !== "local")?.label ??
    "ubuntu-latest";
  const lines = [
    "# MiniRunner route job. Paste this into a private repository workflow.",
    "# Jobs that should follow the router need `needs: route` and `runs-on: ${{ needs.route.outputs.runner }}`.",
    "# Provider priority:",
  ];
  config.providers.forEach((provider, index) => {
    const cap =
      provider.monthly_cap_percent != null
        ? ` monthly cap ${provider.monthly_cap_percent}%`
        : "";
    lines.push(
      `# ${index + 1}. ${provider.name} [${provider.kind}] runs-on: ${provider.label}${cap}`,
    );
  });
  lines.push(`jobs:
  route:
    name: route
    runs-on: ubuntu-latest
    outputs:
      runner: \${{ steps.pick.outputs.runner }}
    steps:
      - name: Private repositories only
        run: |
          if [ "\${{ github.event.repository.private }}" != "true" ]; then
            echo "MiniRunner refuses public repositories."
            exit 1
          fi
      - name: Pick runner from ${config.router.state_variable}
        id: pick
        env:
          MINIRUNNER_STATE: \${{ vars.${config.router.state_variable} }}
          OFFLINE_TIMEOUT_SEC: "${config.router.offline_timeout_sec}"
          MAC_LABEL: "${mac}"
          FALLBACK_LABEL: "${fallback}"
        run: |
          python3 - <<'PY'
          import json, os, time
          raw = os.environ.get("MINIRUNNER_STATE", "").strip()
          timeout = int(os.environ.get("OFFLINE_TIMEOUT_SEC", "300"))
          mac_default = os.environ.get("MAC_LABEL", "")
          fallback = os.environ.get("FALLBACK_LABEL", "ubuntu-latest")
          runner = fallback
          try:
              state = json.loads(raw) if raw else {}
              updated = int(state.get("updated_at") or 0)
              age = time.time() - updated
              free_slots = int(state.get("free_slots") or 0)
              mac = state.get("mac_label") or mac_default
              overflow = state.get("overflow_label") or fallback
              if raw and age <= timeout and free_slots > 0:
                  runner = mac
              elif raw and isinstance(state, dict) and "overflow_label" in state:
                  runner = overflow
              else:
                  runner = fallback
          except Exception:
              runner = fallback
          with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as handle:
              handle.write(f"runner={runner}\\n")
          PY
  build:
    name: build
    needs: route
    runs-on: \${{ needs.route.outputs.runner }}
    steps:
      - uses: actions/checkout@v4
      - name: Build
        run: echo "MiniRunner routed this job to $RUNNER_NAME"
`);
  return lines.join("\n");
}

export function stateJson(
  freeSlots: number,
  macLabel: string,
  overflowLabel: string,
  updatedAt: number,
): string {
  return JSON.stringify({
    free_slots: freeSlots,
    mac_label: macLabel,
    overflow_label: overflowLabel,
    updated_at: updatedAt,
  });
}
