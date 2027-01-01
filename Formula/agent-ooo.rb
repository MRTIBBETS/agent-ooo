class AgentOoo < Formula
  desc "Spa retreats for your AI. Reset, refresh, relax."
  homepage "https://github.com/mrtibbets/agent-ooo"
  version "0.6.0"
  license "Apache-2.0"

  on_macos do
    if Hardware::CPU.arm?
      url "https://github.com/mrtibbets/agent-ooo/releases/download/v0.6.0/agent-ooo-aarch64-apple-darwin.tar.gz"
      sha256 "791a8e7b1747dcae00e38c679e6a89e56d731277718621ea080f02cc2d023aa1"
    end
  end

  on_linux do
    if Hardware::CPU.intel?
      url "https://github.com/mrtibbets/agent-ooo/releases/download/v0.6.0/agent-ooo-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "86154e09509f87ac5a645986a68142177e6c86838be5f988315ab66f178afd61"
    end
    if Hardware::CPU.arm?
      url "https://github.com/mrtibbets/agent-ooo/releases/download/v0.6.0/agent-ooo-aarch64-unknown-linux-gnu.tar.gz"
      sha256 "b06b3fbcec62382a81f460dc11a5626030e1bc3aed5368b4fb68243342e332ce"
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
