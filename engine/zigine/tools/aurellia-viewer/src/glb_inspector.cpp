#include "aurellia_viewer/glb_inspector.hpp"
#include <cstdint>
#include <fstream>
#include <iostream>
#include <vector>
#include <cstring>

namespace aurellia::viewer {
static std::uint32_t u32(const unsigned char* p) { return std::uint32_t(p[0]) | (std::uint32_t(p[1])<<8) | (std::uint32_t(p[2])<<16) | (std::uint32_t(p[3])<<24); }
int inspect_glb(const std::filesystem::path& file) {
    std::ifstream f(file, std::ios::binary); if (!f) { std::cerr << "error: cannot open " << file << '\n'; return 2; }
    unsigned char h[12]; f.read(reinterpret_cast<char*>(h), 12); if (f.gcount()!=12) { std::cerr << "error: truncated GLB\n"; return 2; }
    const auto magic=u32(h), version=u32(h+4), length=u32(h+8);
    if (magic != 0x46546C67u) { std::cerr << "error: invalid GLB magic\n"; return 2; }
    std::cout << "GLB inspection\n  version: " << version << "\n  declared size: " << length << " bytes\n";
    std::uint32_t json_len=0,json_type=0; unsigned char ch[8]; f.read(reinterpret_cast<char*>(ch),8);
    if (f.gcount()==8) { json_len=u32(ch); json_type=u32(ch+4); }
    std::cout << "  JSON chunk: " << json_len << " bytes (type 0x" << std::hex << json_type << std::dec << ")\n";
    std::string json(json_len, '\0'); if (json_len) f.read(json.data(), json_len);
    auto count_key=[&](const char* key){ std::size_t n=0,p=0; std::string k="\""+std::string(key)+"\""; while((p=json.find(k,p))!=std::string::npos){++n;p+=k.size();} return n; };
    std::cout << "  meshes: " << count_key("meshes") << " JSON array key occurrence(s)\n";
    std::cout << "  materials: " << count_key("materials") << "\n";
    std::cout << "  nodes: " << count_key("nodes") << "\n";
    std::cout << "  animations: " << count_key("animations") << "\n";
    return 0;
}
}
