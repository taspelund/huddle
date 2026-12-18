module m;
  import "DPI-C" context function int f(input int a, output bit [7:0] b);
  export "DPI-C" function g;
  import "DPI-C" pure function real sin(real x);
  export "DPI-C" task t;
  import "DPI-C" c_h = function void h();
  function int g();
    return 1;
  endfunction
endmodule
