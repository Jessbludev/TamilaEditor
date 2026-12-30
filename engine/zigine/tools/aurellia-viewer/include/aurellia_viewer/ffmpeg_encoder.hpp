#pragma once
#include <filesystem>
#include <string>
namespace aurellia::viewer {
struct VideoSettings { int width=1280; int height=720; int fps=60; int crf=18; std::string codec="libx264"; };
class FfmpegEncoder { public: static int encode_png_sequence(const std::filesystem::path&, const std::filesystem::path&, const VideoSettings&, bool); static bool available(); };
}
