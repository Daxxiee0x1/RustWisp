cask "rustwisp" do
  arch arm: "arm64", intel: "x64"

  version "1.0.0"
  sha256 arm:   "70fd5f18dc4e1cb5196972f750f654804689d9ec74efb1a77cb677b52460be51",
         intel: "c3d925b4d84c2dbb3dba4aa74de102205a9a433c6f75ef4a15fda8fcc5708f71"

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
