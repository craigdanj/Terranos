// The CLAP entry point for the clap-wrapper builds (CLAP, VST3, AUv2).
//
// Terranos's Rust plugin is linked in as a static library that exports
// `terranos_entry_*`; this file turns them into the `clap_entry` symbol that
// clap-wrapper's VST3 and AU shims (and CLAP hosts) look for.

#include <clap/clap.h>

extern "C"
{
  bool terranos_entry_init(const char *plugin_path);
  void terranos_entry_deinit(void);
  const void *terranos_entry_get_factory(const char *factory_id);

#ifdef __GNUC__
#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Wattributes"
#endif

  const CLAP_EXPORT struct clap_plugin_entry clap_entry = {CLAP_VERSION, terranos_entry_init,
                                                           terranos_entry_deinit,
                                                           terranos_entry_get_factory};

#ifdef __GNUC__
#pragma GCC diagnostic pop
#endif
}
