/* For the Linux AppImage on x86-64 (build-appimage.sh). A program linked on glibc 2.43 or newer asks for the new
   versions of these libm functions, and so does not start on an older system. The linker sends the program's calls
   here (--wrap), and these call the versions every x86-64 glibc has. */
__asm__(".symver old_acosf, acosf@GLIBC_2.2.5");
__asm__(".symver old_acoshf, acoshf@GLIBC_2.2.5");
__asm__(".symver old_asinf, asinf@GLIBC_2.2.5");
__asm__(".symver old_atan2f, atan2f@GLIBC_2.2.5");
__asm__(".symver old_coshf, coshf@GLIBC_2.2.5");
__asm__(".symver old_sinhf, sinhf@GLIBC_2.2.5");

float old_acosf(float x);
float old_acoshf(float x);
float old_asinf(float x);
float old_atan2f(float y, float x);
float old_coshf(float x);
float old_sinhf(float x);

float __wrap_acosf(float x) { return old_acosf(x); }
float __wrap_acoshf(float x) { return old_acoshf(x); }
float __wrap_asinf(float x) { return old_asinf(x); }
float __wrap_atan2f(float y, float x) { return old_atan2f(y, x); }
float __wrap_coshf(float x) { return old_coshf(x); }
float __wrap_sinhf(float x) { return old_sinhf(x); }
