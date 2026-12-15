# Bundled Windows third-party license sources

These files are byte-for-byte copies of members from the versioned upstream source archives. Archive and extracted-member SHA-256 values were checked against the preserved C01 source inputs before copying. URLs identify the original download locations; this change used the already preserved archives in `c01-validation-run-4/source/build/c01-third-party-sources-20261214-win-a/archives`.

| Project/version | Original download URL | Archive SHA-256 | Original filename in archive | Bundled filename | Extracted file SHA-256 |
| --- | --- | --- | --- | --- | --- |
| SDL_image 1.2.4 | https://www.libsdl.org/projects/SDL_image/release/SDL_image-1.2.4.tar.gz | `c295b5fdb8c51fd363a351b9ca66b1d3c50f99d5610a0629d719757a35139032` | `SDL_image-1.2.4/COPYING` | `SDL_image-1.2.4-LGPL-2.0.txt` | `a3317e252193a3d65734dd1af68da9956e50e04cd4827824b90765893886d0c4` |
| SDL_mixer 1.2.6 | https://www.libsdl.org/projects/SDL_mixer/release/SDL_mixer-1.2.6.tar.gz | `89f94840b1b42ddfe53a8aee415331516f1bbdd942b42d25e74906a332cdf22a` | `SDL_mixer-1.2.6/COPYING` | `SDL_mixer-1.2.6-LGPL-2.0.txt` | `a3317e252193a3d65734dd1af68da9956e50e04cd4827824b90765893886d0c4` |
| libiconv 1.9.1 | https://ftp.gnu.org/gnu/libiconv/libiconv-1.9.1.tar.gz | `ace5af6c576181a489382fa5339a2e5561284512c41989f4eff61ca09ac3583a` | `libiconv-1.9.1/COPYING.LIB` | `libiconv-1.9.1-GNU-Library-GPL-v2.txt` | `d7bf9d064ac3e5840f9dd02422b7eeec4f1fd03f37fadbd043602be5e882304f` |
| libxml2 2.6.20 | https://download.gnome.org/sources/libxml2/2.6/libxml2-2.6.20.tar.gz | `28d088b4059873f1f2133857add76547d1ad3fa70f3c545bb0b4166565a80185` | `libxml2-2.6.20/Copyright` | `libxml2-2.6.20-MIT.txt` | `013556ff1aa847ac0e365337321c200eee1c69051db8870db37002c852a4e98d` |
| zlib 1.2.3 | https://zlib.net/fossils/zlib-1.2.3.tar.gz | `1795c7d067a43174113fdf03447532f373e1c6c57c08d61d9e4e9be5e244b05e` | `zlib-1.2.3/README` | `zlib-1.2.3.txt` | `365db9b693fda6c66ddd97d81ae3eb17be32c890909553973a77439d85900494` |
| JPEG 6b | https://www.ijg.org/files/jpegsrc.v6b.tar.gz | `75c3ec241e9996504fe02a9ed4d12f16b74ade713972f3db9e65ce95cd27e35d` | `jpeg-6b/README` | `IJG-JPEG-6b.txt` | `4cf9c190f184019b61c36bcc49d4a24ffeb2a838c6f1690d6c4db14cfb2d0478` |

The separately verified SDL 1.2.14 source file is `SDL-1.2.14-COPYING.txt`; its existing, unchanged provenance is in `SDL-1.2.14-PROVENANCE.txt`. The packager copies it to `licenses/SDL-1.2.14-LGPL-2.1.txt`.

The SDL_image and SDL_mixer `COPYING` members are byte-identical copies of the 23,244-byte GNU Library General Public License Version 2 text; this explains their identical hashes. The libiconv `COPYING.LIB` member also identifies itself as **GNU Library General Public License Version 2, June 1991**. Its bundled and package output name reflects that text.
