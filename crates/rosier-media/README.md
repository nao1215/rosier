# rosier-media

The part of [Rosier](https://github.com/nao1215/rosier) that reads pictures, videos and comics. It decodes them, plays videos through libmpv, reads comic archives and PDFs, and handles color, size, turns and metadata.

It is published because Rosier needs it. The API follows what Rosier needs and changes without notice, so a new version can break your code.

It links the system's libturbojpeg. With the feature `vendored-turbojpeg` it builds libjpeg-turbo from source, which needs cmake and nasm. libmpv is loaded when a video is opened.

MIT license. The weights in `assets/artcnn-c4f16.bin` are from [ArtCNN](https://github.com/Artoriuz/ArtCNN), also under the MIT license.
