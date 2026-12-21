class AgentOoo < Formula
  desc "Spa retreats for your AI. Reset, refresh, relax."
  homepage "https://github.com/mrtibbets/agent-ooo"
  version "0.5.0"
  license "Apache-2.0"

  on_macos do
    if Hardware::CPU.arm?
      url "https://github.com/mrtibbets/agent-ooo/releases/download/v0.5.0/agent-ooo-aarch64-apple-darwin.tar.gz"
      sha256 "6851bd3942da6a19747a2bf5ff16f35ed686ec9e4dc7c72c4d3f2c6ee930b512"
    end
  end

  on_linux do
    if Hardware::CPU.intel?
      url "https://github.com/mrtibbets/agent-ooo/releases/download/v0.5.0/agent-ooo-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "89171e0ceef67f0c7847de6743e2d279dd1de8101e772643ec271f09a4471849"
    end
    if Hardware::CPU.arm?
      url "https://github.com/mrtibbets/agent-ooo/releases/download/v0.5.0/agent-ooo-aarch64-unknown-linux-gnu.tar.gz"
      sha256 "9b68a9c226224f930a9be927f71bb1cd0bfb1a4b23227b1b4474488d4f7095db"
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
