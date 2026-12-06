# Template: release.yml fills @VERSION@ and @SHA256@ and pushes it to anubhavitis/homebrew-thanos.
class Thanos < Formula
  desc "Deletes node_modules, target/, .next in idle checkouts & outdated next-darwin"
  homepage "https://github.com/anubhavitis/thanos"
  url "https://github.com/anubhavitis/thanos/releases/download/v@VERSION@/thanos-v@VERSION@-aarch64-apple-darwin.tar.gz"
  version "@VERSION@"
  sha256 "@SHA256@"

  depends_on arch: :arm64
  depends_on :macos

  def install
    bin.install "thanos"
  end

  def caveats
    <<~EOS
      Watch something, then enable the daily jobs:
        thanos add repo <path> [at HH:MM]
        thanos setup
    EOS
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/thanos --version")
  end
end
