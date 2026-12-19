import { en } from "./en";
import { es } from "./es";
import { ja } from "./ja";
import { ko } from "./ko";
import { fill, type Locale, type MessageKey } from "./types";
import { zh } from "./zh";

const catalogs: Record<Locale, Record<MessageKey, string>> = { en, ko, zh, ja, es };

const EXACT: Record<string, MessageKey> = {
  "Auto-restart KeepAlive is available on macOS. The rest of the dashboard still works here.": "msgKeepAliveElsewhere",
  "Keep container memory times concurrency inside this Mac's RAM, with room left for macOS.": "msgRamUnder16",
  "RAM is under 8 GB. Use one small worker.": "msgRamUnder8",
  "Free disk is under the 25 GB cache watermark. Cleanup will run sooner.": "msgDiskWatermark",
  "Free disk is under the 12 GB hard floor. MiniRunner will not start new workers until you free space.": "msgDiskFloor",
  "Install Colima, start it, then check again. Linux workers need Colima, Docker Desktop, or OrbStack.": "msgInstallRuntime",
  "Start Colima, Docker Desktop, or OrbStack, then check again. The daemon is installed but not running.": "msgStartRuntime",
  "Colima is running": "msgColimaRunning",
  "Colima is installed but not running": "msgColimaStopped",
  "Colima is running.": "msgColimaReady",
  "Homebrew is not installed. Install Homebrew, then install Colima again.": "msgBrewMissing",
  "Homebrew could not install Colima.": "msgColimaBrewFailed",
  "Colima did not start.": "msgColimaStartFailed",
  "Colima setup runs on macOS.": "msgColimaMacOnly",
  "Colima is installed, but the environment check did not see it running.": "msgColimaCheckFailed",
  "LaunchAgent KeepAlive is available on macOS. This system cannot load it.": "msgLaunchAgentUnsupported",
  "LaunchAgent KeepAlive is available on macOS. There is no plist to remove here.": "msgLaunchAgentNothing",
  "KeepAlive is loaded and will relaunch MiniRunner.": "msgKeepAliveLoaded",
  "The plist is installed, but launchctl has not loaded it.": "msgPlistNotLoaded",
  "Auto-restart is off.": "msgAutoRestartOff",
  "Public repositories are rejected. MiniRunner only serves private repositories.": "msgPublicRejected",
  "Repository is private.": "msgRepoPrivate",
  "Organization is visible to this credential. The route job still refuses public repositories.": "msgOrgVisible",
  "GitHub credentials were rejected.": "msgAuthRejected",
  "This target is public. MiniRunner only serves private repositories.": "msgTargetPublic",
  "Authenticated, the target is private, and runner and variable access both succeeded.": "msgConnectionOk",
  "Some GitHub checks failed.": "msgChecksFailed",
  "Opening the GitHub App manifest in your browser.": "msgOpeningManifest",
  "Waiting for GitHub to redirect back to this Mac.": "msgWaitingRedirect",
  "Exchanging the manifest code for the app id and private key.": "msgExchanging",
  "GitHub returned a state token that does not match this attempt.": "msgStateMismatch",
  "The GitHub callback server stopped.": "msgCallbackStopped",
  "GitHub App creation timed out after 5 minutes.": "msgManifestTimeout",
  "The GitHub state token did not match. Close this tab and start again from MiniRunner.": "msgStateMismatchTab",
  "Create the GitHub App before detecting an installation.": "msgCreateAppFirst",
  "GitHub App private key is not in the Keychain": "msgAppKeyMissing",
  "GitHub PAT is not in the Keychain": "msgPatMissingKeychain",
  "GitHub App id is missing. Create the app or enter the id.": "msgAppIdMissing",
  "Install the app and detect the installation id.": "msgInstallAndDetect",
  "Installation token was not issued.": "msgTokenNotIssued",
  "GitHub App id and installation id are required": "msgIdsRequired",
  "Docker is running": "msgDockerRunning",
  "Docker is installed but not running": "msgDockerStopped",
  "OrbStack is running": "msgOrbstackRunning",
  "OrbStack is installed but not running": "msgOrbstackStopped",
  "Replace your-org-or-repo with the real organization or owner/repo.": "msgReplaceTarget",
  "The target could not be checked.": "msgTargetUnchecked",
  "Skipped because the repository is public.": "msgSkippedPublic",
  "not checked": "msgNotChecked",
  "MiniRunner command failed": "commandFailed",
  Authentication: "checkAuth",
  "Private target": "checkPrivate",
  "Runner access": "checkRunners",
  "Variables access": "checkVariables",
};

const PATTERNS: Array<{ pattern: RegExp; key: MessageKey; names: string[] }> = [
  { pattern: /^Installation (\S+) matches (.+)\.$/, key: "installMatch", names: ["id", "login"] },
  {
    pattern: /^Using the only installation (\S+) \((.+)\)\. Confirm it belongs to this target\.$/,
    key: "installOnly",
    names: ["id", "login"],
  },
  { pattern: /^Saved app id (.+)\. The private key is in the Keychain\.$/, key: "savedApp", names: ["id"] },
  { pattern: /^Install the app on the private target: (.+)$/, key: "installTargetDetail", names: ["url"] },
  { pattern: /^Opening (.+) so GitHub can create the app\.$/, key: "openingUrl", names: ["url"] },
  { pattern: /^Open this URL in your browser: (.+) \((.+)\)$/, key: "openUrlFailed", names: ["url", "error"] },
  {
    pattern: /^The private key is in the Keychain, but config\.toml was not saved: (.+)$/,
    key: "keySavedConfigFailed",
    names: ["error"],
  },
  { pattern: /^No installation matches (.+)\. GitHub returned: (.+)$/, key: "noInstallation", names: ["target", "body"] },
  { pattern: /^GitHub installations returned HTTP (\d+)$/, key: "installationsHttp", names: ["status"] },
  { pattern: /^([\d.]+) GB$/, key: "ramUnderDetail", names: ["gb"] },
  { pattern: /^([\d.]+) GB free of ([\d.]+) GB$/, key: "diskFreeOf", names: ["free", "total"] },
  {
    pattern: /^(.*) is not installed\. Another container runtime is already running\.$/,
    key: "runtimeOther",
    names: ["name"],
  },
  { pattern: /^(.*) is installed but not running$/, key: "runtimeInstalled", names: ["name"] },
  { pattern: /^(.*) is not installed$/, key: "runtimeMissing", names: ["name"] },
  { pattern: /^(.*) is running$/, key: "runtimeRunning", names: ["name"] },
];

export function localizeText(locale: Locale, text: string): string {
  const exact = EXACT[text];
  if (exact) return catalogs[locale][exact];
  for (const item of PATTERNS) {
    const match = item.pattern.exec(text);
    if (!match) continue;
    const vars: Record<string, string> = {};
    item.names.forEach((name, index) => {
      vars[name] = match[index + 1] ?? "";
    });
    return fill(catalogs[locale][item.key], vars);
  }
  return text;
}

const TOKENS: Record<string, MessageKey> = {
  idle: "statusIdle",
  busy: "statusBusy",
  draining: "statusDraining",
  exited: "statusExited",
  normal: "pressureNormal",
  warn: "pressureWarn",
  critical: "pressureCritical",
  cpu: "reasonCpu",
  memory: "reasonMemory",
  disk_floor: "reasonDiskFloor",
  manual: "reasonManual",
  drain: "reasonDrain",
  initial: "reasonInitial",
  change: "reasonChange",
  heartbeat: "reasonHeartbeat",
  offline: "reasonOffline",
};

export function localizeToken(locale: Locale, token: string): string {
  const key = TOKENS[token];
  return key ? catalogs[locale][key] : token;
}
