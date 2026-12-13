cask "rustwisp" do
  arch arm: "arm64", intel: "x64"

  version "1.0.0"
  sha256 arm:   "REPLACE_ARM64_SHA256_BY_RELEASE_WORKFLOW",
         intel: "REPLACE_X64_SHA256_BY_RELEASE_WORKFLOW"

  url "https://github.com/Daxxiee0x1/RustWisp/releases/download/v#{version}/RustWisp-macos-#{arch}.dmg"
  name "RustWisp"
  desc "Pure native Rust desktop client for WhatsApp (zero WebView, zero telemetry)"
  homepage "https://github.com/Daxxiee0x1/RustWisp"

  livecheck do
    url :url
    strategy :github_latest
  end

  app "RustWisp.app"

  zap trash: [
    "~/Library/Application Support/RustWisp",
    "~/Library/LaunchAgents/app.rustwisp.desktop.plist",
  ]
end
