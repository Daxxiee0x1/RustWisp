cask "rustwisp" do
  arch arm: "arm64", intel: "x64"

  version "1.0.1"
  sha256 arm:   "174ccd84ebd9c7122df7ec2f836a3cf0e3be8648535d46213e5f70a054572f0b",
         intel: "3bece8bf34e8543ccdd0ec30b735bbfdbf1c36312c6ac59d8247a746f3a3b54f"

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
