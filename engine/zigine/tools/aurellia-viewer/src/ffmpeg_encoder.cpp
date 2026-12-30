#include "aurellia_viewer/ffmpeg_encoder.hpp"
#include <cstdlib>
#include <iostream>
#include <sstream>

namespace aurellia::viewer {
static std::string shell_quote(const std::string& s) {
    std::string out = "'";
    for (char c : s) { if (c == '\'') out += "'\\''"; else out += c; }
    return out + "'";
}

bool FfmpegEncoder::available() {
    return std::system("ffmpeg -version > /dev/null 2>&1") == 0;
}

int FfmpegEncoder::encode_png_sequence(const std::filesystem::path& frames,
                                       const std::filesystem::path& output,
                                       const VideoSettings& s,
                                       bool keep_frames) {
    if (!available()) { std::cerr << "error: ffmpeg was not found in PATH\n"; return 127; }
    std::filesystem::create_directories(output.parent_path().empty() ? "." : output.parent_path());
    std::ostringstream cmd;
    cmd << "ffmpeg -hide_banner -loglevel error -y -framerate " << s.fps
        << " -i " << shell_quote((frames / "frame_%06d.png").string())
        << " -vf scale=" << s.width << ":" << s.height << ":flags=lanczos"
        << " -c:v " << shell_quote(s.codec)
        << " -preset medium -crf " << s.crf
        << " -pix_fmt yuv420p -movflags +faststart " << shell_quote(output.string());
    const int rc = std::system(cmd.str().c_str());
    if (rc == 0 && !keep_frames) {
        for (auto const& e : std::filesystem::directory_iterator(frames)) {
            if (e.path().extension() == ".png") std::filesystem::remove(e.path());
        }
        std::error_code ec; std::filesystem::remove(frames, ec);
    }
    return rc;
}
}
