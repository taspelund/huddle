class c;
  function new(string name = "");
    super.new(name);
  endfunction : new
  function  new2();
  endfunction:new
  // The header is not supported, so the function is kept as written.
  function new(x y z);
  endfunction : new
  int   a;
endclass
