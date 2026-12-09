class AgentOoo < Formula
  desc "Spa retreats for your AI. Reset, refresh, relax."
  homepage "https://github.com/mrtibbets/agent-ooo"
  version "0.4.0"
  license "Apache-2.0"

  on_macos do
    if Hardware::CPU.arm?
      url "https://github.com/mrtibbets/agent-ooo/releases/download/v0.4.0/agent-ooo-aarch64-apple-darwin.tar.gz"
      sha256 "97f51dfbde0bc489ec1afa4d3220747069d910bb7399a3e0f165bf2d16f210e1"
    end
  end

  on_linux do
    if Hardware::CPU.intel?
      url "https://github.com/mrtibbets/agent-ooo/releases/download/v0.4.0/agent-ooo-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "c6fc22d571a4c163919acc97ac937011c726f5db9bc3e3202ca8fd4f0ebbbca8"
    end
    if Hardware::CPU.arm?
      url "https://github.com/mrtibbets/agent-ooo/releases/download/v0.4.0/agent-ooo-aarch64-unknown-linux-gnu.tar.gz"
      sha256 "bb0ff3a26ad1a2f0d07064e7ab67de4a873a730a29601b884bf4fb0f504bdb61"
    end
  end

  def install
    bin.install "agent-ooo"
    bin.install "ooo"
    bin.install "agent-ooo-mcp"
  end

  test do
    system "#{bin}/agent-ooo", "--help"
    system "#{bin}/ooo", "--help"
    system "#{bin}/agent-ooo-mcp", "--help"
  end
end
