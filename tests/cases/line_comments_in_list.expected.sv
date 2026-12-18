package p;
  typedef enum integer {
    SeedTypeKeyIv,  // key and IV, then advance the primitive
    // before the key stream becomes usable.
    SeedTypeStateFull  // the full state
  } seed_type_e;
endpackage
