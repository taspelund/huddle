module subroutines;
  function automatic logic [7:0] add(input logic [7:0] a, input logic [7:0] b);
    return a + b;
  endfunction

  function void reset_all();
    count = 0;
  endfunction : reset_all

  function integer clog2;
    input integer value;
    begin
      clog2 = 0;
      while (value > 1) begin
        value = value >> 1;
        clog2 = clog2 + 1;
      end
    end
  endfunction

  task automatic send(input logic [7:0] data, output logic ok, ref logic busy);
    @(posedge clk);
    busy = 1;
    ok   = data != 0;
  endtask

  task wait_cycles(int n = 1);
    repeat (n) @(posedge clk);
  endtask

  initial begin
    send(8'h12, ok, busy);
    wait_cycles(.n(3));
    void'(add(1, 2));
    result = add(.a(x), .b(y));
  end
endmodule
