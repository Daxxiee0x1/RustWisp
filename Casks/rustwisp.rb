cask "rustwisp" do
  arch arm: "arm64", intel: "x64"

  version "1.0.3"
  sha256 arm:   "9e5f3d83223501917a71be4d7ed896c2cedcfef801d11c66511e48476f9b8690",
         intel: "c5a436808b1dc5580ea4eac6dca1e89276110cd7403aae09c64123e079e4774f"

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
