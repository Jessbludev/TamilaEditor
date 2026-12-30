#include "aurellia_viewer/cli.hpp"
#include "aurellia_viewer/ffmpeg_encoder.hpp"
#include "aurellia_viewer/glb_inspector.hpp"
#include <filesystem>
#include <iostream>
#include <string>
#include <vector>

namespace aurellia::viewer {
static void help() {
 std::cout << R"(Aurellia Viewer CLI 0.1
Usage:
  aurellia-viewer inspect <model.glb>
  aurellia-viewer encode <frames-dir> --output video.mp4 [options]

Options for encode:
  --fps 30|60              Output frame rate (default: 60)
  --resolution 360p|480p|720p|1080p
  --crf N                   H.264 quality, default 18
  --codec libx264           Encoder (default: libx264)
  --keep-frames             Keep source PNG frames
  --help

The encode command expects frame_000000.png, frame_000001.png, ...
The interactive model viewer is an optional raylib backend and is deliberately
separated from the FFmpeg encoder.
)";
}
static bool value(int& i,int argc,char** argv,const char* name,std::string& out){ if(std::string(argv[i])==name && i+1<argc){out=argv[++i];return true;} return false; }
static bool resolution(const std::string& x,int& w,int& h){ if(x=="360p"){w=640;h=360;return true;} if(x=="480p"){w=854;h=480;return true;} if(x=="720p"){w=1280;h=720;return true;} if(x=="1080p"){w=1920;h=1080;return true;} return false; }
int run_cli(int argc,char** argv){
 if(argc<2){help();return 1;} const std::string cmd=argv[1];
 if(cmd=="--help"||cmd=="help"){help();return 0;}
 if(cmd=="inspect"){if(argc<3){std::cerr<<"error: missing model path\n";return 2;} return inspect_glb(argv[2]);}
 if(cmd=="encode"){
   if(argc<3){std::cerr<<"error: missing frames directory\n";return 2;}
   std::filesystem::path frames=argv[2], output="capture.mp4"; VideoSettings s; bool keep=false;
   for(int i=3;i<argc;++i){ std::string v;
     if(value(i,argc,argv,"--output",v)){output=v;continue;}
     if(value(i,argc,argv,"--fps",v)){s.fps=std::stoi(v);continue;}
     if(value(i,argc,argv,"--resolution",v)){if(!resolution(v,s.width,s.height)){std::cerr<<"error: invalid resolution\n";return 2;}continue;}
     if(value(i,argc,argv,"--crf",v)){s.crf=std::stoi(v);continue;}
     if(value(i,argc,argv,"--codec",v)){s.codec=v;continue;}
     if(std::string(argv[i])=="--keep-frames"){keep=true;continue;}
     std::cerr<<"error: unknown option "<<argv[i]<<'\n';return 2;
   }
   if(s.fps!=30 && s.fps!=60){std::cerr<<"error: fps must be 30 or 60\n";return 2;}
   std::cout<<"Encoding "<<frames<<" -> "<<output<<" at "<<s.width<<"x"<<s.height<<" @ "<<s.fps<<" FPS\n";
   return FfmpegEncoder::encode_png_sequence(frames,output,s,keep);
 }
 std::cerr<<"error: unknown command\n";help();return 2;
}
}
