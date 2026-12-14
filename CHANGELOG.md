# Changelog

## [0.7.2](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/compare/v0.7.1...v0.7.2) (2026-12-14)


### Bug Fixes

* **backend:** cap the CSV size and the photo pixel count of an upload ([8e31b4d](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/8e31b4dde3a7c0f81d6155e3278f9f7e9da8721b))
* **backend:** cap the CSV size and the photo pixel count of an upload ([c9c98be](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/c9c98be7e18a4d775958359f1f3b9e7b4df502be))
* **backend:** cap the decoded size of a JPEG at the scale of its decode ([167f08a](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/167f08a4afcd7f52dde2ef69c656d990bdfe8f05))
* **backend:** cap the decoded size of a PNG and the size of a Git LFS pointer ([f34a230](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/f34a230721606ba491ef4e876d8d662631a5aa2f))
* **backend:** cap the number of cells of a submitted CSV ([b4c69ce](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/b4c69cebe759d4331f2eb975e4eb4a48118bb53c))
* **backend:** keep 10 000 issues for one check ([3c716bf](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/3c716bfe59bbeb5344a509ec6f9ca01caf3142bb))
* **backend:** keep 1000 issues for each file of a check ([de33e20](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/de33e20a1e384b58376b67be64eacf5bd00592bd))
* **backend:** one memory budget for the checks and the photo conversion ([6d2fd07](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/6d2fd07d6d380bbd656ab13ff24bc7be4cd532af))
* **backend:** run two checks of the validator at a time ([02c98ff](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/02c98ff128c106bf230cd5dd577d9f78807b9382))

## [0.7.1](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/compare/v0.7.0...v0.7.1) (2026-12-14)


### Bug Fixes

* **specimen:** plain text for a reference with no citation yet ([dd4a26a](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/dd4a26a340461c0756d5dd591f8f740534d016ba))
* **specimen:** plain text for a reference with no citation yet ([f5d33cb](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/f5d33cb796fe44624dbcddf4816ecd09d9c31a0b))

## [0.7.0](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/compare/v0.6.0...v0.7.0) (2026-12-11)


### Features

* **backend:** keep a valid upload of /validate for /contributions ([bcff1cf](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/bcff1cf9f473ce505f187a5b89496169c2ee6b56))
* **submit:** upload the files once ([a8d7499](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/a8d7499aac648ab68795c180fa0ccce146d1c890))
* **submit:** upload the files once ([83563dc](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/83563dc5d3574ea6b617fc8a7dd4abbe463e9e56))

## [0.6.0](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/compare/v0.5.0...v0.6.0) (2026-12-11)


### Features

* **about:** acknowledgements from the EESD laboratory ([ae3d7b9](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/ae3d7b9fe23d2918c40d45de01b8c9dd0bc0ea16))
* **about:** acknowledgements from the EESD laboratory ([6232fe4](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/6232fe42bf0f485ac29c3850218058aa75b7eac0))
* **backend-rs:** a contribution is a job, as the library with background=True ([1fb5526](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/1fb5526bcca7fa77dc22602c0bcd34c6f25dd88d))
* **backend-rs:** port the contribution import to Rust, to measure it ([13d29b3](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/13d29b391ae8437565fefcf768c5a9a4b507a0d1))
* **backend-rs:** port the GitHub side of a contribution to Rust ([034d431](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/034d431c4da691475922d5d2b081da590bf8a57b))
* **backend-rs:** port the submission validator of mmw-data 0.4.1 ([f554178](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/f55417861be89d0901d54afceeeba5638becdfcf))
* **backend-rs:** Rust port of the backend, built as a second image ([b665706](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/b6657066b2712ecc527d5a2b93e522c1be510059))
* **backend-rs:** serve the routes of the Python backend ([e96670f](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/e96670fa871b0c4335cd4ec13fc33e758ec55eaf))
* **backend:** decode photos at a reduced size, mmw-data with references ([87c9ef4](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/87c9ef4067c22cdeadca84d4f73879fa5cdabe95))
* **backend:** keep contribution files on disk, one photo in memory at a time ([9ba9dda](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/9ba9dda185cf3e37356c10dd53e98042f81032e8))
* **backend:** keep contribution files on disk, one photo in memory at a time ([b27cecb](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/b27cecb398d782456f12313e89576d3c271735c0))
* **backend:** make the Rust service the only backend ([3a37bc0](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/3a37bc00afab0611a168c6f86fd6bff13e19554a))
* **backend:** make the Rust service the only backend ([45045b0](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/45045b0d383a72a498f1bdb2ff872be9424f7052))
* **backend:** mmw-data reads one file at a time, no uv override ([719d59f](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/719d59fea82282545c0f74eb5c7da2b0d63a4d09))
* **backend:** run a submission as a job that the Submit page polls ([93cec1e](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/93cec1e8c80cd17d71fe2f11e0b98723ec560a6c))
* **frontend:** references file in the starter kit, Reference may be empty ([d3850d8](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/d3850d8a29e8068a568523ae7d7433fea900f38c))
* **submit:** poll a submission that the server runs as a job ([04fd617](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/04fd61743e9a61d181cdcec62c56f5f9ce0dd1a2))
* **submit:** run a submission as a job that the page polls ([0446130](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/044613010fdfbc7a4d35319477a53c94e1249fe7))
* **submit:** upload progress, and the upload limits from the server ([cd6300a](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/cd6300a94b478282f35a56dfca752b622e99a2c6))
* **submit:** upload progress, and the upload limits from the server ([198ac32](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/198ac320220c8ad8ae69e134d17e7fcce1da675b))
* the 76-column dataset without N, mmw-data 0.4.0 ([75d8725](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/75d872509b86287cd2a553fa029760d3eb4dcd97))


### Bug Fixes

* **backend-rs:** a setting name matches in any case, as in dynaconf ([9f40ea4](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/9f40ea49060928d8231dfc907edcf54128ab40d4))
* **backend-rs:** file cap, 405 body and unsafe path text as Python ([3d73f53](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/3d73f53cb6384906a32c7af80513980e84e8f49a))
* **backend-rs:** read the rest of a body over the limit before the 413 ([0b78c2f](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/0b78c2f754b9509132d5b94e6b57015fd2231538))
* **backend-rs:** refuse an LFS pointer size over 4300 digits, as Python ([5ff3ff5](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/5ff3ff515bbd4a3cb21bfc000f74176752689a8c))
* **backend-rs:** the benchmark waits for the job of a contribution ([6d182f8](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/6d182f8b0e931f3cf2446929803aee8fc514237b))
* **backend-rs:** try an LFS upload again after a server error ([fdd8d93](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/fdd8d93594afb345b8150a7a29e3559a3162f04a))
* **backend-rs:** try an LFS upload again after a server error ([276afb3](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/276afb39946b454d804d5f0dc80e47b4a827ab03))
* **backend-rs:** writable /tmp in the static image ([2e72255](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/2e722553bc7d330c2214b741d55ed2c2de380cee))
* **frontend:** say when the server fails a check or a submission ([b2ed3b8](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/b2ed3b89e16bfc2b21823f4b271dc5497f876342))
* **submit:** no limit of 8 specimens, review request on the data repository ([d58b885](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/d58b885d3bba9fa7b8cbc57a6fa6f7638024705d))
* **submit:** no limit of 8 specimens, review request on the data repository ([97a6b6d](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/97a6b6d5b804d3c180da660e063ec811cc5d8d65))
* **submit:** own message when the result of a job is not known ([3e4f145](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/3e4f14584a073527235a98114fcb7500eb6886b3))

## [0.5.0](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/compare/v0.4.0...v0.5.0) (2026-12-10)


### Features

* **submit:** show progress while the submission is sent ([565569d](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/565569db8755ebbc7fb22e899a5cc1ff7dc05782))

## [0.4.0](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/compare/v0.3.2...v0.4.0) (2026-12-10)


### Features

* **contribute:** upload photos to Git LFS ([85f4d5e](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/85f4d5e6920a00be8312d148254ab8c0e168db97))
* **contribute:** upload photos to Git LFS from the backend ([efd2cf0](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/efd2cf08f27f49a4af653e68bd63251664f8300a))
* **frontend:** add an acknowledgements section to About, to complete ([cc87b96](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/cc87b9631e1dc1ac2f8d09c78076b81ed04516a8))
* **frontend:** apply EESD's feedback of 19.11.2026 ([#71](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/issues/71)) ([8f3e94d](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/8f3e94dfccf645288819e14536ba838321a5acb5))
* **frontend:** keep the Overview selection in the Database, quiet flows ([3030456](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/30304564c179e08b5a2cb10d2f30e6f1016cf5e3))
* **frontend:** order the Overview donuts as the axes of the flows ([0429704](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/042970409d37b6d6ff83b37a4d0c147a9f8a6ee9))
* **frontend:** show 3 decimals on every value of a decimal column ([6ee6868](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/6ee686880702e6a62f3db84446bd16f1d17d10ca))
* **frontend:** show the points of both bilinear methods at once ([2043379](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/204337945374341934126af77a2f8d7dd666d7e1))
* **submit:** send JPEG and PNG photos with the submission ([e31557d](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/e31557dc9ef1b527046b922df1679d9f6601f296))


### Bug Fixes

* **backend:** base image on alpine 3.25 for sqlite-libs 3.54.1 ([#129](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/issues/129)) ([0aae142](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/0aae14270f89bfb911efb860e4de6b47068d3ba5))
* **backend:** cap streamed bodies and prune the rate limiter ([5097c62](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/5097c62d16d7f51fe1666716a28b47cf631b3ec0))
* **backend:** pillow 13 for its critical and high findings ([138330c](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/138330ce58d3cb7f130894b1e100f51f76c1f2f8))
* **backend:** pillow 13 for its critical and high findings ([274e38a](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/274e38a93a647bf96feaa8991192f8bd83db9c92))
* **frontend:** draw the chart of a specimen with only max or cracking points ([66fc3d2](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/66fc3d27ec20d5b5a15186b70b375e4895d64d45))

## [0.3.2](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/compare/v0.3.1...v0.3.2) (2026-12-01)


### Bug Fixes

* **backend:** build the image on Alpine to pass the Trivy gate ([a43a430](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/a43a4308e12a4246f4923c164010cd85ee8270e7))
* **backend:** run as non-root and limit requests ([e5b8865](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/e5b8865b84da5bda7e18755f28eb05669a8b6bfa))
* **deps:** upgrade cross-spawn to 7.1.2 (GHSA-ghv9-86vm-4v8m) ([78504f6](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/78504f639f7a4e5cb5ac87ebc7d899e719264a52))
* **deps:** upgrade vue-i18n and pytest for security advisories ([c9e37cc](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/c9e37cc00cafc2088db277132c0220bec33409f2))
* **frontend:** neutralize CSV formulas and keep http(s) links only ([64b20fd](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/64b20fd9929a0c2d5c6ce08029ced1a296ce7326))
* **frontend:** send security headers from nginx ([e119840](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/e119840b0b7d28e89aa5d944f01c7c76ad01d924))

## [0.3.1](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/compare/v0.3.0...v0.3.1) (2026-11-25)


### Bug Fixes

* **deps:** take enacit4r-contrib 0.6.0 and the data tools 0.2.0 ([b9dc893](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/b9dc893c6b7cdf6731ce97578a1e51251f8f8418))
* **deps:** take enacit4r-contrib 0.6.1 and the data tools 0.2.1 ([34ea7e3](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/34ea7e35f0877d428cf4ceabc1ad310a115a10c1))
* **deps:** take enacit4r-contrib 0.6.1 and the data tools 0.2.1 ([2fd1575](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/2fd1575ccd9232dc9cd07d8f6368ae0a75b0380c))

## [0.3.0](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/compare/v0.1.0...v0.3.0) (2026-11-19)


### Features

* **backend:** ingest an accepted submission into the dataset ([5871ec7](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/5871ec76c25a4de5e0ee125f09ac5f455f6bed86))
* **backend:** serve the contribution API (/validate, /contributions) ([521e6e1](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/521e6e1fd35d4fcfd4d60b2e1d59d653d8683dad))
* **backend:** skip the photo folders with a warning until photos go to git-lfs ([d493783](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/d4937832a888fa7c4f79744dff4c42852ef6b195))
* **backend:** validate contribution submissions with enacit4r-contrib ([8cb9e69](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/8cb9e690abb6f90bb394155832f763376f014970))
* **backend:** warn that a crack method needs its photo before ingest ([1224b12](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/1224b12c2b76ef6c7087746305630fdb67f967a7))
* contribution pipeline (validate and submit from the Submit page) ([afcc217](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/afcc217b7b5e63448685e17a292077e5882ffac7))
* **data:** add EESD's bilinearisation plots (git-lfs) ([76a0bd3](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/76a0bd35c5f9f7d9caa93bf794a27519efb915dc))
* **data:** load the 22/10/2026 delivery with Pavia and EPFL bilinear curves ([72dc3e6](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/72dc3e6f43e7b2ff5b2fd3f85cdefed9c3d53691))
* **data:** load the 22/10/2026 delivery with Pavia and EPFL bilinear curves ([2b59cd7](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/2b59cd7cdfd9a0a2490d3675ed1cfbc756457f45))
* **data:** read the dataset from eesd-modern-masonry-walls-data ([2e5ffc1](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/2e5ffc12a8835a60f39afb8cd592e00d748494ab))
* **data:** read the dataset from eesd-modern-masonry-walls-data ([44dfd4d](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/44dfd4d42daee1a806aec6def41bf026991f9afe))
* **data:** take EESD's revised 22/10/2026 delivery ([a702210](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/a702210ab1baef8a196ce0352843561815276e09))
* **data:** take EESD's revised 22/10/2026 delivery ([575d2d7](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/575d2d726b3f9d2be80431b121fd7408e28c81a9)), refs [#18](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/issues/18) [#19](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/issues/19) [#40](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/issues/40)
* **frontend:** 3-decimal values, new default columns, no How to cite for now ([cec2d26](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/cec2d268aecaf0c882db2f20540c02f9e5c4c545))
* **frontend:** bring the home page flows into view ([88f9693](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/88f969384eaf922ab12c035a6494dfb17af5d403))
* **frontend:** bring the submit page and templates to the new structure ([c831d7a](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/c831d7abe90d5619d93ced6270ccaa25d24f5594))
* **frontend:** every F-d curve on one graph, each with its own toggle ([5007c23](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/5007c238759027284d7b7b426f90554d016bd520)), refs [#38](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/issues/38)
* **frontend:** fold the database filters away, closed by default ([4a37925](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/4a379256d763ea22a63a5784b5f6ff6aec96cc15))
* **frontend:** fold the Visuals summary into the legend line ([a56aba2](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/a56aba2c7584298e130f186c925efc303047064f))
* **frontend:** link variable labels to their glossary row ([c27c947](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/c27c94742def47de0a6bb14967e2364c15b401f3))
* **frontend:** link variable labels to their glossary row ([9214770](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/92147705677d4eeed4f4d8b00f3c53c408f0b24f)), refs [#39](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/issues/39)
* **frontend:** make the EESD header tag a plain link to the lab site ([dcbe30f](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/dcbe30f3e35c64e7e92ff911262a9305fab53b72))
* **frontend:** new default table columns ([6e57bcc](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/6e57bcc679895ec9a684efe698739589fcf3c6ae)), refs [#32](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/issues/32)
* **frontend:** range sliders on the height and axial stress filters ([9d17373](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/9d173733e69e20332c83aaf7ce12e696d0291cf4))
* **frontend:** say that photos wait and that the review request is public ([544d63d](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/544d63d03c1908bf811b0587cec650bca6caade7))
* **frontend:** show a variable's definition on hover, everywhere it appears ([170ebf4](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/170ebf43b2925c725ba560659398e145f1830eeb))
* **frontend:** show numbers to 3 decimals at most ([c30d11e](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/c30d11e927bba1447959261333f01e0811c1b17c)), refs [#33](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/issues/33)
* **frontend:** specimen and download in dialogs, columns in a dropdown ([38e5082](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/38e5082540de3a27bdd202f884478bd7ddb64f08))
* **frontend:** specimen and download in dialogs, columns in a dropdown ([9b88247](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/9b882471a8a354502c8fead99099bdaa96957d58))
* **frontend:** submit page talks to the contribution API ([216b61a](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/216b61a02bce83554c967fa316eba6291a925897))
* **frontend:** take 'How to cite' off the site for now ([627c016](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/627c016c8522aed26663dee83a758d181b5786d6)), refs [#31](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/issues/31)
* **frontend:** UX pass on filters, visuals, tooltips and home page ([ec4ef98](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/ec4ef98759da8705beab89631053adf29d6e7846))
* ingest accepted contributions into the dataset (CSV is the master copy) ([ae1f5b8](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/ae1f5b85f966dabf5daa078309724144533b0bb2))


### Bug Fixes

* **backend:** warn, not refuse, on new text in the fm,t and Gm columns ([af615f2](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/af615f2983233931e4d7bb3025b46924de617ae9))
* **data:** create frontend/public before the copy, it is no longer in git ([bcb65c5](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/bcb65c565e1548851df7d0d33fdfc86c0e18eb86))
* **deploy:** pick the newest data tag without head under pipefail ([3b15863](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/3b15863376ba796af86478796610e64ba6c6d968))
* **docker:** use the nginx/nginx-unprivileged image ([7724a9a](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/7724a9a1192b1646cae36b42c0ccc881d77b0334))
* **docker:** use the nginx/nginx-unprivileged image ([829ec36](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/829ec3677298c4f3262be6e176feddfd40fd8f9a))
* **frontend:** address the review of the N_id and BibTeX changes ([82d4a65](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/82d4a65518562704eb44f4bc8d57a7217913cd76))
* **frontend:** clear the dev-server warnings ([5c21733](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/5c21733adde8ec24375c2380549e0d594fa1c1fe))
* **frontend:** clear the dev-server warnings ([14dcc73](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/14dcc73703116e3051c8e6064f63af1ff46be925))
* **frontend:** drop the postal address from the footer ([470008c](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/470008c6ebfae74f531bdae389fea48af1bf011e))
* **frontend:** drop the postal address from the footer ([1aecd52](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/1aecd5263da80bd98887ce922eedc1c26b22f67e)), refs [#17](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/issues/17)
* **frontend:** export valid SVG figures ([51b2770](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/51b2770e0f462987ebc7c941662baea9eb2cad63))
* **frontend:** fold the header links into a menu on phones ([9fa3182](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/9fa3182d7899225e8d226cedf3daf782d4471090)), refs [#46](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/issues/46)
* **frontend:** give H0/H = 0.5 its own bin ([ff68477](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/ff68477899dce3439f7992c9f64dc64c617c6147))
* **frontend:** keep the pointer cursor on clickable labels with a definition ([9ae30e9](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/9ae30e9ae55d0a49081080227b461824a65ac19e))
* **frontend:** let Institution and Year be picked in Columns ([6d386fa](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/6d386fa84b18474da865a04c6256ae8cd1a3dee6))
* **frontend:** list every H0/H bin in the filter, '&lt; 0.5' included ([3f1b055](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/3f1b0553796df47367f034e1f01f657ef7085eb6))
* **frontend:** no sideways scroll on phones ([a630f2a](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/a630f2aaf278e7f35bb4327b141245b9ecdd86af))
* **frontend:** no subscript in the Institution, Year and ALR labels ([8a38ffc](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/8a38ffc736808e7fd96b7375980d9c01d875982b))
* **frontend:** re-pin the design system to 55fc0a8 ([05dcc5e](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/05dcc5e60a75cca683852856bebd032603c346ec)), refs [#36](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/issues/36)
* **frontend:** return focus to the Menu button when Escape closes it ([6e0044b](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/6e0044bbffe63d1884798389420ca03d6fb41c01))

## [0.1.0](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/compare/v0.0.1...v0.1.0) (2026-10-07)


### Features

* **frontend:** build the Modern Masonry Database front-end ([47b6b6d](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/47b6b6da2d78d487b4e0f7ca123cbf0d5df58b8f))
* **frontend:** use the design system's Vue kit, move all text to en.json ([142abcf](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/142abcff842d74f7c6a6c9545687fddae84715f9))
* **frontend:** serve the specimen photos as WebP ([c9d3b5b](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/c9d3b5b130e0415cc1eeacc22b99a7ba910ccaf3))


### Bug Fixes

* **ci:** pull the LFS photos from the ENAC-IT server in deploy ([a0a064b](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/a0a064b55b36f60d9b69ede91421f57662407762))
* **ci:** use the org's GIT_LFS_AUTH_* secrets ([d6be231](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/d6be2311850575dd196b1b8e26e7558e5f902348))
* **ci:** pin the deploy action to #33's merge commit ([90d1df1](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/90d1df1fd437da75e98124d737d352be5e0e5122))
* **frontend:** install git in the Docker build stage ([a08bf96](https://github.com/EPFL-ENAC/eesd-modern-masonry-walls-db/commit/a08bf9679a7fbc60c30459cc3ab4b9a9435564e0))
